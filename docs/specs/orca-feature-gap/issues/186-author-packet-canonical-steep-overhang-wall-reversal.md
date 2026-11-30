# 186 — Author packet — canonical steep-overhang wall reversal (`overhang_reverse_threshold` / `overhang_reverse_internal_only`, arachne + classic)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–9 + `docs/22_test_quality.md`. Re-derive the next free packet number from disk at authoring time; do not trust a number recorded here.

## Question

Close the overhang-reversal family as the map's Destination requires: the
behaviour must exist and the keys must drive it, not merely be declared.
[185](185-overhang-reverse-threshold-dead-read-and-bound.md) removed
`overhang_reverse_threshold` from `arachne-perimeters.toml` and deleted its
discarded read because canonical's steep-overhang decision point does not
exist in either perimeter generator. This ticket owns building that decision
point and re-adding the keys.

In scope, all three canonical overhang-reversal keys plus the `detect_overhang_wall`
gate they depend on when the classic holder is brought up:

- `overhang_reverse` — **partially live** in `arachne-perimeters` only, on the
  `detect_overhang_wall == false` arm (`g7_reverse` in
  `modules/core-modules/arachne-perimeters/src/lib.rs`). Declared but unread in
  `classic-perimeters.toml`.
- `overhang_reverse_threshold` — **no declaration, no read** since ticket 185.
- `overhang_reverse_internal_only` — declared on both manifests; read by
  arachne into `_overhang_reverse_internal_only` and discarded; unread by
  classic. This is the interim Rule-1 exception 185 did not remove; it is
  returned here.
- `detect_overhang_wall` — live on arachne (the `g7_reverse` conjunct); declared
  but unread on classic (the `manifest_default_reconcile_tdd` roster records it
  as `Unread`).

## Canonical grounding (read from the designated oracle before authoring)

The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive
the path and confirm the files exist at claim time. Cite by file + function,
never by line number.

- `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares
  `overhang_reverse`, `overhang_reverse_internal_only` (both `coBool`, default
  false), `detect_overhang_wall` (`coBool`, default true), and
  `overhang_reverse_threshold` (`coFloatOrPercent`, `min = 0`,
  `max_literal = 20`, `ratio_over = "line_width"`, default
  `ConfigOptionFloatOrPercent(50, true)`). The tooltip says the threshold is
  the overhang length that makes reversal useful, that value 0 reverses on
  every even-from-GUI layer regardless, and that the option is ignored when
  Detect overhang wall is disabled.
- `detect_steep_overhang` (`PerimeterGenerator.cpp`) resolves
  `threshold = config->overhang_reverse_threshold.get_abs_value(extrusion_width)`
  and special-cases `threshold < EPSILON` as steep for both contour and hole.
  Otherwise it offsets the lower layer's slices by
  `threshold - 0.5 * extrusion_width` and tests whether any of the extrusion
  survives the difference. The per-loop extrusion width — not the nozzle
  diameter — is the percent base.
- `traverse_loops` (classic) and `traverse_extrusions` (arachne)
  (`PerimeterGenerator.cpp`) gate the whole pass on
  `overhang_reverse && layer_id % 2 == 1`; when `detect_overhang_wall` is
  false they mark both contour and hole steep; when it is true they run the
  per-loop detection. Arachne has a second arm: after clipping the loop into
  supported and unsupported parts, any `erOverhangPerimeter` part marks that
  loop's contour/hole steep regardless of the threshold; the threshold arm
  itself runs over the supported parts.
- `reorient_perimeters` (`PerimeterGenerator.cpp`) reverses hole loops when
  `steep_overhang_hole` and contour loops when `steep_overhang_contour`;
  `overhang_reverse_internal_only` suppresses the reversal for loops that
  contain an `erExternalPerimeter` path.
- `traverse_loops`/`traverse_extrusions` also force reversal for fuzzy-skin
  loops (`has_fuzzy_skin`), independent of the threshold.

## In-tree facts re-derived when 185 was resolved (re-derive again at authoring)

- `SliceRegionView::prev_layer_boundary` is the previous layer's footprint per
  object, populated from
  `SurfaceClassificationIR.prev_layer_boundaries`; it is present only on
  layers whose `overhang_areas` entry is non-empty (see
  `annotate_overhangs`, `crates/slicer-core/src/algos/overhang_annotation.rs`).
  An authored packet must decide whether that presence gate is sufficient for
  `detect_steep_overhang` or whether the host must carry the lower footprint on
  every layer; state the answer and pin it with a test.
- Both perimeter modules already construct
  `slicer_core::perimeter_spatial::PerimeterSpatialContext` from the region's
  `prev_layer_boundary`, so the signed-distance primitive exists in the guest
  graph without new WIT.
- `arachne-perimeters` emits each `ExtrusionLine` as one closed `WallLoop`; it
  already computes contour-vs-hole from the input winding (`is_contour_line`
  in `build_walls`) and normalizes winding to `wall_direction`. A per-loop
  `g7_reverse` can be composed there; today it is a region-wide bool.
- `classic-perimeters` currently has **no** winding normalization and no
  overhang-reversal read. Bringing classic to parity therefore adds both the
  reversal and the contour/hole classification, or records why classic is out
  of scope for this packet (Rule 9: file the ticket; do not leave it silent).
- The current arachne read resolves the key with
  `require_abs_value("overhang_reverse_threshold", nozzle_diameter_mm)` — the
  wrong percent base (canonical uses the per-loop extrusion width), which is
  why the bound/default can only be settled together with the behavior.
- No packet directory owns this family today. The nearest draft packets
  (`orca-feature-gaps_01`, `_02`, `_03`, `_04`) are part-cooling/prime-tower
  and do not cover overhang reversal.

## Why this is a packet, not direct implementation

It needs a new per-loop geometric decision point in **two** generators, a
contour/hole classification that classic does not yet have, the arachne
supported-vs-unsupported two-arm semantics, the per-loop percent base, and
Rule 8's live differential against the installed OrcaSlicer. That is new
geometry in an existing owner, not config plumbing.

## Required packet shape

- Two-file packet under `docs/spec_packets/`, `status: draft`; next free
  `orca-feature-gaps_<NN>` derived from disk at authoring time.
- Disposition table: zero declaration-only keys; each key names the exact
  decision point and the non-default test that shows emitted wall direction
  changing. `overhang_reverse_internal_only` needs a test where the same steep
  loop reverses or not depending on the flag. `overhang_reverse_threshold`
  needs a case at 0, a small non-zero value, 50%, and a literal above
  `0.5 * width` so the boundary is pinned. The default must be canonical 50%,
  not the removed 0.0; the literal max must be 20 with percent magnitudes
  exempt (ticket 184's `check_extension_percent_magnitude`).
- Rule 8 closure record at `/swarm`: live differential against
  `C:\Program Files\OrcaSlicer\orca-slicer.exe` on a synthetic model, with the
  command, presets, version, and a per-case port-vs-Orca table for both
  holders. No recorded goldens.
- If the packet finds that canonical's arachne supported-vs-unsupported arm is
  itself incoherent under the port's whole-loop representation, record the
  divergence with rationale and file the follow-up rather than silently
  choosing the classic arm.

## Answer

_(unresolved — author the packet, then let `/swarm` implement it.)_
