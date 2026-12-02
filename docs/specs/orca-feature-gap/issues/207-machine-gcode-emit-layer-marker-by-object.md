# 207 — `machine-gcode-emit` reuses the prior layer Z on by-object rows

Type: task
Status: open
Assignee: —
Blocked by: — (the packet's diff only adds the per-instance layer counter and
leaves the layer-window logic unchanged; not introduced by packet 59 by
inspection, though a base-tree run was not performed. Surfaced by packet
`orca-feature-gaps_59_inter-object-block-completeness`'s Rule 8 differential.)
Map: ../map.md

## Filed (Rule 9, 2026-12-01)

Filed from the packet 59 differential run. Slicing the two-cube by-object scene
emits **118** `ERR_MALFORMED_LAYER_MARKER (code 12)` warnings from
`machine-gcode-emit`, while the final G-code's 200 `;LAYER_CHANGE` triples are all
well-formed. The measurement is consistent with the module seeing a different
command ordering than the serializer's output, and it warn-and-passes with the
previous layer's Z context.

## Facts re-derived at filing (never quoted)

- **Reproduction.** `target/debug/pnp_cli.exe slice --model
  target/scratch/orca-diff-58/two_cubes.3mf --config
  target/scratch/orca-diff-199/port_config.json --output
  target/scratch/orca-diff-199/out/port_two.gcode --module-dir
  modules/core-modules --no-default-module-paths --no-progress-events` exits 0
  and writes 419,307 bytes. The config is `print_sequence = "by object"`,
  `printing_by_object_gcode = "M117 obj [current_object_idx]"`, `z_hop = 0.8`.
- **Warning count.** `grep -c ERR_MALFORMED_LAYER_MARKER
  target/scratch/orca-diff-199/port_two.log` → **118**. The first is at command
  index **2554**; the message is `;LAYER_CHANGE at command index N is not followed
  by a ;Z: marker within two commands at injection point layer_change_gcode
  (LayerChange); reusing prior layer Z context`.
- **Final output is well-formed.** A scan of `;LAYER_CHANGE` lines finds **200**
  markers and **0** missing a `;Z:` within the next three lines. So the emitter's
  serialized triples are correct; the mismatch is in the command stream the module
  walks.
- **Module window.** `run_gcode_postprocess`'s `;LAYER_CHANGE` branch sets
  `window_end = (i + 2).min(commands.len() - 1)` and scans `i+1..=i+2` for
  `;Z:`; a `;Z:` at `i+3` (or a stream shape with an intervening command the
  serializer drops) warn-and-passes.

## Question

Find what sits between the module's `;LAYER_CHANGE` and its `;Z:` on the by-object
rows (the `;OBJECT:` marker, a partition seam, a `;TYPE:` or an annotation), then
fix the parser so it resolves the row's own Z instead of reusing the previous
instance's. The fix must preserve the existing by-layer behaviour and the
`ERR_MALFORMED_LAYER_MARKER` warn-and-pass for genuinely malformed streams.

## Required outcomes

- Reproduce the 118 warnings on the two-cube by-object scene.
- Fix the `;LAYER_CHANGE` window (scan to the next `;OBJECT:`/`;LAYER_CHANGE`
  boundary, or use the emitter's row Z) so `[layer_z]` / `[max_layer_z]` render
  the instance's own first-layer Z in `layer_change_gcode` /
  `before_layer_change_gcode` / `time_lapse_gcode`.
- Add a regression test asserting no `ERR_MALFORMED_LAYER_MARKER` warning on a
  two-object by-object stream and that the first layer of the second instance
  sees its own `layer_z`.
- Keep the by-layer stream byte-identical and the module suite green.

### Canonical references (re-derive at claim time; cite file + function)

- `GCode::process_layer` (`src/libslic3r/GCode.cpp`): `m_last_layer_z` /
  `m_max_layer_z` update from the layer's `print_z`; by-object calls it once per
  instance, so the layer context resets with each instance.
- `GCode::placeholder_parser_process` / the per-layer `DynamicConfig` that binds
  `layer_num`, `layer_z` and `max_layer_z` for the layer templates.

### In-tree anchors

- `run_gcode_postprocess`'s `;LAYER_CHANGE` branch and `ERR_MALFORMED_LAYER_MARKER`
  (`modules/core-modules/machine-gcode-emit/src/lib.rs`).
- The by-object partition and marker push in
  `DefaultGCodeEmitter::emit_gcode_for` / `partition_instance_rows`
  (`crates/slicer-gcode/src/emit.rs`; packet 58).
- `LayerContext` (`layer_num`, `layer_z`, `max_layer_z`) and `site_lookup`'s
  `LAYER_VARIABLES` handling.
- The by-object e2e fixture `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`.

## Answer
