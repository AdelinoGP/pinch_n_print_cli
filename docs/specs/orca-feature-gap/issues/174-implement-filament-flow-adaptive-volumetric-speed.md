# 174 — Implement filament flow scaling and adaptive volumetric speed (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool view; 125 resolved 2026-11-27 as ADR-0075)
Map: ../map.md

## Question

Implement **directly** (no packet unless authoring finds a new seam) the three
per-filament extrusion-flow values graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_flow_ratio`, `filament_adaptive_volumetric_speed`, `volumetric_speed_coefficients`

Re-size at claim time under the *packets are for complex implementation only*
rule. All three are emitter-side arithmetic on values the emitter already has
(layer height, line width, per-tool config), so the expected shape is one
session in `crates/slicer-gcode/src/emit.rs` plus a `host-keys.toml` /
`machine-gcode-emit` declaration as the owner requires.

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

- `filament_flow_ratio` (`coFloatsNullable`, per-filament extrusion multiplier):
  `GCode::_extrude` — `_mm3_per_mm *= FILAMENT_CONFIG(filament_flow_ratio)` and
  `e_per_mm /= filament_flow_ratio`, where `e_per_mm3` comes from
  `Extruder::filament_flow_ratio` / `Extruder::filament_crossection`. The
  multiplier therefore scales the *volumetric-speed limit* and the E-rate in a
  way that cancels for a plain extrusion; it is not a naive E-scale. Read
  `_extrude`'s whole block before implementing — a one-line multiplier gets the
  speed clamp wrong.
- `filament_adaptive_volumetric_speed` (`coBools`, default false) +
  `volumetric_speed_coefficients` (`coStrings`, per-filament polynomial
  coefficients): `GCode::_extrude`'s adaptive branch calls
  `GCode::calc_max_volumetric_speed(layer_height, line_width, coefficients)` and
  takes the minimum of the fitted value and `filament_max_volumetric_speed`.
- `filament_max_volumetric_speed` is already live in this tree
  (`HOST_RUNTIME_KEYS`, `DefaultGCodeEmitter`'s automatic role speed); the
  adaptive fit is the missing companion, not a replacement.

### Tree state (re-derive at claim time)

- Zero occurrences of `filament_flow_ratio`, `filament_adaptive_volumetric_speed`
  and `volumetric_speed_coefficients` under `crates/` / `modules/` / `xtask/`.
  The `print_flow_ratio` / `outer_wall_flow_ratio` rows in
  `ORCA_CONFIG_PADDING` are rule-2 padding, not evidence.
- `DefaultGCodeEmitter` already computes the per-move `mm3_per_mm` and resolves
  automatic role speed against `filament_max_volumetric_speed`
  (`crates/slicer-gcode/src/emit.rs`); it reads the active tool's
  `ResolvedConfig` (per-tool configs exist since ticket 118 / ADR-0068).
- No polynomial-fit helper exists; `GCode::calc_max_volumetric_speed`'s
  coefficient parsing/validation has no port counterpart.

### Implementation notes

- Declare the keys at the owner the tree actually uses: the emitter's flow /
  speed computation, with `vector_scope = tool` (packet 54). `filament_flow_ratio`
  is a per-tool scalar, not a list.
- Keep defaults byte-identical: default flow ratio `1.0`, adaptive off, empty
  coefficients. Every key needs an AC at a non-default value (rule 6).
- `volumetric_speed_coefficients` is a per-filament *string* vector in Orca
  (e.g. `"a,b,c"`). Decide the port's typed shape (string-list indexed by tool
  vs parsed scalar list) from the tree's existing conventions; the
  `get-float-list` / `get-string-list` accessors land in packet 54.
- Validate malformed coefficient strings the way canonical does (parse failure
  falls back to the non-adaptive value; record the exact behaviour from
  `GCode::calc_max_volumetric_speed`).
- If the implementation needs a new IR/WIT field or a second module, stop and
  re-file as a packet in the answer rather than growing this ticket.

Resolved when the three keys drive non-default emission changes with tests, or
when the claim-time re-size re-files the work as a packet with the reason
recorded.

## Answer
