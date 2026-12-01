# 201 — By-object template conditionals in machine G-code (`{if print_sequence != "by object"}`)

Type: task
Status: open
Assignee: —
Blocked by: — (coordinate with
[199](199-inter-object-block-completeness.md) for the `change_filament_gcode`
by-object branch and DEV-168 / ticket 27's `time_lapse_gcode` gate)
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from packet `orca-feature-gaps_58_by-object-emission`'s Rule 8 differential
run against the installed OrcaSlicer 2.5.1 (vendor stamp `2.8.0.16`): the port's
by-object emission produces byte-identical single-object output across the two
modes (AC-8), while the installed binary does **not**, and one whole class of that
delta has no carrier.

## Facts re-derived at filing (never quoted)

- **Oracle** (`D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`), machine
  profile templates: `resources/profiles/BBL/machine/Bambu Lab A1 0.4 nozzle.json`
  (and `A1 mini`, `A2L`) wrap both `time_lapse_gcode` and the timelapse-recording
  half of `machine_end_gcode` in
  `{if !spiral_mode && print_sequence != "by object"}`; `resources/profiles/Creality/machine/Creality Hi 0.4 nozzle.json`
  (and its 0.2/0.6/0.8 siblings) wrap `time_lapse_gcode` in
  `{if !spiral_mode && print_sequence != "by object" && layer_num != 0}`. The A2L's
  `time_lapse_gcode` additionally gates its `g39` clamping-detection block on
  `{if !spiral_mode && (print_sequence != "by object" || clear_to_x0)}`.
- **Oracle, third read site:** `resources/profiles/BBL/machine/Bambu Lab H2C 0.4 nozzle.json`
  `change_filament_gcode` branches on
  `{if (print_sequence == "by object" && !has_wipe_tower)}` to run
  `M628 S0 F1 L10.0` + a 10 mm `VFLUSH` where the by-layer path runs `M628 S0`.
- **Installed binary** (`C:\Program Files\OrcaSlicer\orca-slicer.exe`, 2.5.1):
  single-cube scene sliced `--print-sequence=by object` vs `by layer` — the
  by-layer body carries 100 per-layer `; SKIPPABLE_START` / `; SKIPTYPE: timelapse`
  blocks, the by-object body **zero**; the emitted config block shows the raw
  template (`; time_lapse_gcode = ...`) in both, so the difference is template
  evaluation, not configuration. Evidence:
  `target/scratch/orca-diff-58/out/single_byobject/plate_1.gcode`,
  `target/scratch/orca-diff-58/out/single_bylayer/plate_1.gcode`.

## Question

Canonical's placeholder parser evaluates `print_sequence` inside **user-visible
machine templates** (`time_lapse_gcode`, `machine_end_gcode`, `change_filament_gcode`),
so a by-object print silently suppresses the timelapse block every layer and the
end-of-print timelapse recording, and switches the toolchange flush shape. This
port's template processing (`machine-gcode-emit`) has no `print_sequence` in its
placeholder environment and its `time_lapse_gcode` gate is the printer-structure
gate recorded as `DEV-168` (ticket 27), so none of these branches exist.

Decide and implement the port's answer:

1. Does `machine-gcode-emit`'s placeholder environment gain `print_sequence` /
   `has_wipe_tower` so profile templates can branch as canonical's do (and then the
   BBL-style templates above must be reproduced for the port's shipped defaults)?
   Or is the behaviour pinned in code at the gate (suppress `time_lapse_gcode` under
   `ByObject`, matching the templates' net effect)?
2. The `change_filament_gcode` by-object/no-tower flush branch (`M628 S0 F1 L10.0` +
   `VFLUSH`) — belongs with [199](199-inter-object-block-completeness.md)'s
   inter-object completeness or here?
3. The downstream cooling delta (by-layer layer-time counts the timelapse blocks,
   by-object does not — measured feedrates `F10655` vs `F13548` on the same model)
   is carriers 180/181/200; confirm no double-count once this lands.

Owner: `modules/core-modules/machine-gcode-emit` (template/gate surface), with
`DEV-168` amended or closed as the ruling dictates.

## Answer
