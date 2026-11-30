# 185 — `overhang_reverse_threshold` is a dead advisory read with a tighter-than-canonical literal bound

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Surfaced by [184](184-typed-config-resolution-rejects-real-wire-spellings.md)
while grounding the `float_or_percent` percent-magnitude bounds rule
(2026-11-30). The key is declared and read, but it drives nothing, and its
declared bound is tighter than canonical's.

### What was measured

- `modules/core-modules/arachne-perimeters/arachne-perimeters.toml` declares
  `[config.schema.overhang_reverse_threshold]` as
  `type = "float_or_percent"`, `default = "0.0"`, `min = 0.0`, `max = 10.0`,
  `unit = "mm"`, described as *"Advisory for the G7 test; full steep-detection
  logic is out of scope for packet 151."*
- `modules/core-modules/arachne-perimeters/src/lib.rs` reads it as
  `let _overhang_reverse_threshold = config.require_abs_value(..., nozzle_diameter_mm)`
  and discards the value. A dead read: no decision point consumes it. Its base
  is the nozzle diameter, where canonical's `ratio_over` is `line_width`.
- Canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares it
  `coFloatOrPercent` with `min = 0`, `max_literal = 20`,
  `ratio_over = "line_width"`, and default `ConfigOptionFloatOrPercent(50, true)`;
  `PerimeterGenerator.cpp`'s steep-overhang detection uses
  `threshold = config->overhang_reverse_threshold.get_abs_value(extrusion_width)`,
  with 0 meaning "reverse on every even layer regardless".

### Why it matters

1. **Rule 1 (no declaration-only keys).** The key is in a manifest and read, but
   the read is discarded — it satisfies a parity count without covering the
   behaviour. Ticket 184's fix is what lets canonical's `"50%"` reach this
   read at all (previously the slice aborted at resolution).
2. **Bound divergence.** The port's literal `max = 10.0 mm` rejects values
   canonical accepts up to `max_literal = 20`; and the port's default `0.0`
   differs from canonical's `50%` (0 means "always reverse", so a ported
   behaviour would start in the opposite mode).
3. `classic-perimeters.toml` does **not** declare the key at all, so the
   classic holder's overhang reversal has no threshold input even as an
   advisory declaration.

### What to do

Re-derive the canonical read and decide:
- implement the steep-overhang reversal on the arachne holder (and the classic
  holder if the same behaviour applies) with a non-default-value test that shows
  the threshold changing emitted wall direction; or
- remove the declaration and the dead read, and return the key to the queue as
  unimplemented (Rule 1's prescribed disposition).

Either way, align the literal bound with canonical's `max_literal = 20` or
record the tighter bound as a deliberate divergence with its rationale.

Resolved when the key either drives canonical's steep-overhang reversal with a
non-default test, or is out of the manifest and counted unimplemented — and the
bound/default question is settled either way.
