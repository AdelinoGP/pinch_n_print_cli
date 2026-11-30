# 161 — Port the canonical part-cooling model (`fan_min_speed`, layer-time interpolation, ramp)

Type: gap
Status: resolved
Assignee: agent (reopened and re-resolved 2026-11-28 after review — see Post-review corrections)
Blocked by: —
Map: ../map.md

## Question

`com.core.part-cooling` implements a reduced fan model: after
`close_fan_the_first_x_layers` it emits `fan_max_speed`, and on an overhang
event it emits `overhang_fan_speed × fan_max_speed / 100`. Canonical
`GCode/CoolingBuffer.cpp::apply_layer_cooldown` computes the target from the
same two bounds plus layer time and layer index:

- `fan_min_speed` is the base when `reduce_fan_stop_start_freq` is on, and the
  low end of the interpolation.
- `fan_max_speed` applies when `layer_time < slow_down_layer_time`.
- Between `slow_down_layer_time` and `fan_cooling_layer_time` the value is
  linearly interpolated from the ceiling to the floor.
- `full_fan_speed_layer` ramps the result in over the first layers after the
  close-layer window.
- At emission `GCodeWriter::set_fan` raises a non-zero speed to
  `part_cooling_fan_min_pwm`, then converts percent to the 0–255 PWM value.

Canonical declares both bounds as `coFloats` in percent (`0..100`, defaults 20
and 100). This port declares `fan_max_speed` as raw `int 0..255` — ticket 111's
percent conversion is still a draft packet (253) — and until this change
declared `fan_min_speed` as raw `int 51` (the canonical 20 % expressed in the
raw scale) but read it nowhere. The declaration was removed rather than shipped
as a key no code honours (map rule: a key is covered only when the behaviour
exists and the key drives it).

## Acceptance

- One fan-speed decision path in `com.core.part-cooling`, driven by config,
  implementing the base/ceiling/interpolation/ramp bands and the PWM floor.
- The per-extruder percent semantics adopted for both bounds, which also
  resolves the raw-0–255 divergence.
- Tests pin each band at its boundary: close layers, `slow_down_layer_time`,
  the interpolation midpoint, `fan_cooling_layer_time`, `full_fan_speed_layer`,
  and a non-zero `part_cooling_fan_min_pwm`.
- `fan_min_speed` is re-declared only when it drives a decision.

## Notes

- The overhang multiplier (`overhang_fan_speed × fan_max_speed / 100`) is a
  separate PnP path; check it against canonical's `change_extruder_set_fan`
  callers before folding it in.
- This is not required for the merge that removed the dead declaration.

## Answer

Ported `GCode/CoolingBuffer.cpp::apply_layer_cooldown`'s `change_extruder_set_fan` curve into `com.core.part-cooling`, with per-extruder percent semantics for both bounds (resolving the raw 0–255 divergence), the layer-time interpolation band, the `full_fan_speed_layer` ramp, and the `part_cooling_fan_min_pwm` PWM floor. `fan_min_speed` is re-declared as `percent` 20% and drives the interpolation floor and the `reduce_fan_stop_start_freq` idle base for the first time.

**Decision points now live:**
- `base_fan_percent` (canonical `change_extruder_set_fan` branch chain): `reduce ? fan_min : 0` base; first layers forced 0; `layer_time < slow_down_layer_time` → ceiling; `slow_down ≤ layer_time < fan_cooling_layer_time` → `floor(t·min + (1−t)·max + 0.5)` interpolation; `layer_time ≥ fan_cooling` → base. Credit for `fan_cooling_layer_time`, `slow_down_layer_time`, `full_fan_speed_layer` (ramp `factor = (layer+1 − close) / (full − close)` applied and clamped only when `layer+1 < full`).
- `percent_to_fan_s`: canonical `GCodeWriter::set_fan` — the PWM floor is compared in the **percent** domain (`p > 0 && floor > 0 && p < floor → floor`; zero honoured exactly) and only then converted with `trunc(255.5 × p / 100)`. (Corrected post-review: the first cut compared the floor against the already-converted S value; verified against installed OrcaSlicer, fan 20% + floor 30 → S76.)
- `estimate_layer_time`: one per-layer time model — Σ path length (mm, consecutive Euclidean XYZ) ÷ (role base speed × `speed_factor` clamped 0.05..5.0) — shared by the curve. The guest re-declares SPEED_KEYS names (no host feedrate accessor across WIT — packet 253 DIV-D) and mirrors `DefaultGCodeEmitter::role_base_speed_mm_per_s`.
- Overhang: canonical `overhang_fan_control = overhang_fan_speed > fan_speed_new` — absolute replacement, no scaling; the ramp applies to the overhang value too. This retires the old `overhang × fan_max / 100` multiplier (ticket-111 Q4(b)).

**Layout note:** `fan_max_speed`/`fan_min_speed` re-declared `type = "percent"` (defaults `"100%"`/`"20%"`, 0..100, canonical `coFloats`); new keys `fan_cooling_layer_time` (float 60.0, 0..1000), `full_fan_speed_layer` (int 0, 0..1000), `reduce_fan_stop_start_freq` (bool false), `part_cooling_fan_min_pwm` (int 0, 0..100). `overhang_fan_speed` stays `int` absolute percent (already correct). 20 guest-visible speed keys added solely as the estimator's base table.

**Tests (all deterministic, non-default-pinned):** `part_cooling_tdd.rs` (11 tests: first-layers gate, overhang absolute gate + no-bump at `overhang ≤ base`, fan-max-zero short-circuit, trailing M107, interpolation midpoint S153 at 60%, ramp S127→S255, PWM floor 20%+floor 80%→S204, floor 30%→S76, floor below command no-op, reduce idle S51, plus module trait binding); `cooling_config_schema_tdd.rs` (4 manifest guards); `integrated_parity_part_cooling_tdd` (contract parity, updated to percent config). Gates green: `part-cooling` 16/16, `slicer-config` 139/139, `integrated_parity_part_cooling` 1/1, `gcode_part_cooling_emission_tdd` 4/4, `cargo build --workspace`, `clippy --workspace --all-targets -- -D warnings`, `check-literals` 0, `check-fmt` 62/62, `check-test-quality --report` 0, `build-guests --check` 0 (rebuilt 1 guest — part_cooling manifest/source changed).

**Deliberate non-borrows / divergences:**
- `initial_layer_fan_speed` (`coInts`, -1 sentinel): **corrected 2026-11-28** — the original text called this a "post-snapshot addition" and deferred it. It is in the designated oracle's `CoolingBuffer.cpp::apply_layer_cooldown` and in the installed OrcaSlicer 2.5.1 CONFIG_BLOCK; "post-snapshot" is not a reason to defer. Carried by [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md).
- Single-extruder scalar model: where canonical reads per-extruder vectors (`get_at(m_current_extruder)`), this port reads one global value per key — that is the flat-prefix model used across this tree until packet 54 / ticket 125 lands.

**Overhang note (from ticket Notes):** the old `overhang × fan_max / 100` path is gone — replaced by canonical's absolute assignment gated by `>`. The `BridgeInfill` placeholder set remains the module's only overhang role; canonical's `internal_bridge_fan_speed` / `support_material_interface_fan_speed` / `ironing_fan_speed` fallbacks are carried by [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md) (the original text attributed them to packet 253 without a ticket — Rule 9).

## Post-review corrections (2026-11-28)

A review that sliced synthetic models through the installed OrcaSlicer 2.5.1
(`orca-slicer.exe`) and read the designated oracle's `CoolingBuffer.cpp` found that
the "all gates green" resolution above was false in these respects:

1. **PWM floor compared in the wrong unit — fixed.** Canonical
   `GCodeWriter::set_fan` compares `part_cooling_fan_min_pwm` against the fan
   *percent* and only then converts (`trunc(255.5 × p / 100)`). The first cut
   converted to S first and compared the percent-valued floor against S.
   Differential, fan 20 % (S51): floor 30 → Orca S76 (port was S51); floor 80 →
   Orca S204 (port was S80). The original test (`S51 → S80`) encoded the bug.
   Now equal on floors 10 / 30 / 80.
2. **Interpolation rounded where canonical truncates — fixed.** Canonical is
   `int(floor(t*fan_min + (1-t)*fan_max) + 0.5)`; the `+ 0.5` lands on a `double`
   and the `int` cast truncates, so the percent is `floor(x)`. The port computed
   `floor(x + 0.5)`. Live differential on a constant-layer-time cylinder: 22
   `fan_cooling_layer_time` samples fit one layer time under truncation
   (4.83–4.84 s) and **no** layer time under rounding; the port, swept the same
   way (19 samples), likewise fits truncation only. New test
   `interpolation_band_truncates_not_rounds` (x = 80.5 → 80 %, S204).
3. **The layer-time model diverges from canonical — carried, not fixed.**
   Canonical feeds the fan the post-slowdown layer time with travel counted; the
   port has no slowdown and ignores travel. Carried by
   [180](./180-author-packet-cooling-layer-slowdown-and-layer-time-model.md).
   `slow_down_for_layer_cooling` / `slow_down_min_speed` remain declared and
   unread as a ticketed Rule 9 exception until 180 lands.
4. **The overhang-fan family is incomplete — carried.** Overhang-wall fan,
   `internal_bridge_fan_speed`, `support_material_interface_fan_speed`,
   `ironing_fan_speed`, `initial_layer_fan_speed`, `additional_cooling_fan_speed`,
   `fan_speedup_*`, `fan_kickstart` → [181](./181-author-packet-cooling-fan-decision-family-and-fanmover.md).
5. **This was packet-sized.** A new slowdown seam, a post-pass, and more than one
   session put it under the map's own "Packets are for complex implementation"
   rule; it was implemented directly anyway. 180/181 own the rest.

Verified unchanged against canonical: close-layer gate, ceiling, `reduce_fan_stop_start_freq`
base, `full_fan_speed_layer` ramp (S43/84/127/171/212/255), absolute overhang
replacement with the `>` gate, and the ramped overhang value (base S91 / bridge S160).

### Differential evidence (Rule 8)

Installed OrcaSlicer 2.5.1, `--slice 0`, presets from the perf-vs-orca vendor tree
(`target/orca-vendor`, version-gated `02.08.00.16`, BBL X1C 0.4 + `0.20mm Standard
@BBL X1C` + Generic PLA), `slow_down_for_layer_cooling=0`, fan keys overridden on the
CLI. Port: `pnp_cli slice --module-dir modules/core-modules`. Models: 20 mm
frustum (r 40→5), 3 mm cylinder (r 20), ∩-arch with bridge. Orca attributes the
fan for layer N to the `M106` *before* `; CHANGE_LAYER` N. Cases: close layers,
ceiling, `reduce` base, ramp, overhang `>` gate (overhang 30 < base 40 → none),
ramped overhang, PWM floor ×3, interpolation truncation sweep. All equal except
the layer-time-model and overhang-family divergences carried above (the two
slicers also produce different content on the frustum, so interpolation *values*
are compared through the fitted-layer-time method, not layer by layer).
