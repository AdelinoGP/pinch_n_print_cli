# 175 — Implement filament shrinkage compensation (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool view; 125 resolved 2026-11-27 as ADR-0075)
Map: ../map.md

## Question

Implement **directly** the two per-filament shrinkage keys graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_shrink`, `filament_shrinkage_compensation_z`

### Canonical behaviour (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

- `Print::has_same_shrinkage_compensations` returns false when the used
  extruders disagree on either key.
- `Print::shrinkage_compensation` returns `{100/xy%, 100/xy%, 100/z%}` when all
  used filaments agree, and `Vec3d::Ones()` (identity) when they do not. The
  values are percentages where 100 means no scaling; `z` also participates in
  the build-height validation in `Print::validate`.
- The scale is applied to the **object transform before slicing**
  (`print_objects_from_model_object(*model_object, shrinkage)` in
  `PrintApply.cpp`) and reaches `PrintObject::update_slicing_parameters`, so
  layer heights and XY geometry are both scaled by the pre-slice transform —
  not by the emitter.
- Because the value is one whole-print scale, this is a degenerate per-filament
  key: the per-filament vector exists to enforce agreement, not to scale each
  tool differently. Implement it that way and record the divergence (canonical
  silently ignores a disagreeing vector; the port may choose a fatal error —
  rule 4 allows a better answer with rationale).

### Tree state (re-derive at claim time)

- Zero occurrences of both keys under `crates/` / `modules/` / `xtask/`.
- The prepass and runtime already carry object transforms
  (`mesh_ir.objects[].transform`, `object_world_z_extent` in
  `crates/slicer-model-io/src/loader.rs`), and `run_slice_shared`
  (`crates/slicer-runtime/src/run.rs`) already runs pre-slice validation
  (`validate_printable_height`, `validate_support_layer_heights`) — the
  natural home for the scale and its build-height check.
- There is no print-wide scale step and no `Print::shrinkage_compensation`
  equivalent.

### Implementation notes

- Owner: the pre-slice runtime / prepass transform, **not** `slicer-gcode`.
  Re-derive the exact seam (loader vs `run_slice_shared` vs prepass) at claim
  time; the transform must apply before layer planning so layer heights and
  `printable_height` see the scaled object.
- Declare both keys with `vector_scope = tool` (packet 54). Read the per-tool
  values from the resolved configs, apply canonical's agreement rule, and
  validate the scaled Z extent against `printable_height` (canonical's
  error message is its own class — pick a port-consistent `ModelLoadError` /
  `SliceRunError`).
- Defaults (100 / 100) must be byte-identical to today. Non-default ACs: a
  same-value vector at 99% scales the object; a disagreeing vector follows the
  chosen rule (identity or fatal, as recorded).
- If the scaling needs a new IR field or a new stage, stop and re-file as a
  packet with the reason recorded.

Resolved when the keys drive a non-default pre-slice scale with tests, or the
claim-time re-size re-files it with the reason.

## Answer
