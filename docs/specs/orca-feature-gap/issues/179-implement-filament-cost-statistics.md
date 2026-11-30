# 179 — Implement filament cost statistics (direct)

Type: task
Status: resolved
Assignee: wayfinder session (ses_dd546c985ffeldvHx5DxzLBnhj) — claimed & resolved 2026-11-30
Blocked by: — (the 171 premise dissolved at claim time 2026-11-30: `filament_cost` is `VectorScope::None` and the stats consumer is host-side, so no packet-54 per-tool view is needed — see Answer)
Map: ../map.md

## Question

Implement **directly** the one per-filament statistics key graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_cost`

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

- `Extruder::filament_cost` returns `m_config->filament_cost.get_at(m_id)`.
- `GCode::_do_export` sums per-filament cost for the footer statistics:
  `filament_cost = filament_weight * extruder.filament_cost() * 0.001`; it also
  charges the wipe-tower share
  (`(extruded_volume - extruder.extruded_volume()) * density * 0.001 * cost *
  0.001`).
- `GCodeProcessor` records `filament_costs` and emits the cost tags from the
  same per-tool values.

### Tree state (re-derive at claim time)

- `filament_cost` is already declared as a `string-list` host key
  (`crates/slicer-ir/src/resolved_config.rs`, `HOST_RUNTIME_KEYS`) for
  CONFIG_BLOCK emission, but **no consumer** reads it.
- The statistics block exists: `filament_stats_comment_block`
  (`crates/slicer-gcode/src/m73.rs`) emits `filament used [mm]`,
  `[cm3]`, `[g]` (per tool) and the estimated time. There is no cost line.
- `DEV-175` clause (d) records the omission deliberately (packet
  `orca-feature-gaps_29_printer-timing-emitter`, authored under ticket 56, adds the
  **printer**-hour cost only; it does not add the filament-cost total). This
  ticket adds the filament half — the two are independent lines in the same
  block, so this one does **not** wait on 283. (Note: that draft packet's
  local `DEV-175` identifier is not the `docs/DEVIATION_LOG.md` `DEV-175`
  row — do not file a duplicate deviation.)
- Packet 54's design note classifies `filament_cost` as
  `VectorScope::None` (whole-list, not a per-tool scalar). Honest read: the key
  is a genuine per-filament vector in canonical, but the port's existing
  declaration is `string-list` and the stats consumer indexes it by tool, so
  keeping it whole-list is valid — **do not migrate it to a tool scalar inside
  this ticket** unless the claim-time read finds a per-tool override need.
  Record the choice.

### Implementation notes

- Add the canonical footer lines at the statistics seam. Decide whether the
  port emits both `; filament cost = ...` (per tool) and
  `; total filament cost = ...` by reading `GCode::_do_export`'s exact output
  and the port's footer conventions; do not invent a label (DEV-175 (b)'s
  precedent — the printer-cost label was flagged as PnP-invented).
- Inputs: per-tool grams from the existing `PrintEstimate`
  (`estimate.extruded_volume_mm3` + `filament_density`) and per-tool cost from
  the `filament_cost` list. A missing/short list must fail closed or omit the
  line (choose and record; canonical's `filament_cost > 0` guard omits
  zero-cost lines).
- Defaults (unauthored `filament_cost`) must be byte-identical to today — the
  line is omitted, exactly as now.
- Non-default AC: a two-tool print with distinct costs and densities emits the
  expected per-tool and total cost lines; a zero-cost tool is omitted per
  canonical.
- If the work needs a new IR/WIT field or a new module, stop and re-file as a
  packet with the reason recorded.

Resolved when the cost line is emitted at non-default values with tests, or the
claim-time re-size re-files it.

## Answer

**Resolved 2026-11-30 by direct implementation (wayfinder session
ses_dd546c985ffeldvHx5DxzLBnhj), verified by a live differential against the
installed `orca-slicer.exe` (Rule 8) as recorded below.**

### Claim-time corrections

- **The `171` blocker dissolved.** Packet 54's per-tool view is not needed:
  `filament_cost` is 172's own `VectorScope::None` (whole-list) and its only
  consumer is host-side (`DefaultGCodeEmitter::emit_gcode` →
  `filament_stats_comment_block`), so the whole-list read reaches the decision
  point with no WIT/module surface. Choice recorded per the ticket: the key
  stays a whole-list `HOST_RUNTIME_KEYS` `string-list` row
  (`crates/slicer-ir/src/resolved_config.rs`); not migrated to a tool scalar.
- **The AC's "a zero-cost tool is omitted per canonical" is falsified for
  final file bytes** and the tests pin the canonical behaviour instead (see
  the Rule-8 table, case D): the installed binary zero-fills unpriced/unused
  slots (`; filament cost = 0.06, 0.00`); what canonical omits is the whole
  line when no tool passes the nested guard. Oracle: the emission-time
  `append` gap fill writes literal `0` for skipped ids in
  `DoExport::update_print_stats_and_format_filament_stats`, and
  `GCodeProcessor::run_post_process` → `process_used_filament` (both cited by
  function, `GCode.cpp` / `GCode/GCodeProcessor.cpp`) then rewrites the line to
  `filaments_count` values with no zero-suppression.

### What landed

- `filament_stats_comment_block` (`crates/slicer-gcode/src/m73.rs`) now takes
  the per-tool `filament_cost` list (Orca `coFloats`, money/kg) alongside the
  densities and appends canonical's byte-exact
  `; filament cost = <per-tool, \", \"-joined, %.2>` and
  `; total filament cost = <%.2>` lines after the `[g]` line. Arithmetic is
  canonical's: `filament_weight = extruded_volume × filament_density × 0.001`
  [g], `cost = filament_weight × filament_cost × 0.001` [money]; the total
  accumulates the unrounded values. Nested guard per
  `update_print_stats_and_format_filament_stats`: a tool contributes only when
  `filament_weight > 0 && filament_cost > 0`; skipped extruding tools keep
  their slot as `0.00` (canonical `append` zero-gap-fill, confirmed live); the
  line exists only when some tool passes the guard — so unauthored / all-zero
  costs keep the export byte-identical (the default `coFloats { 0. }`).
- `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) gains the
  `filament_costs: Vec<f64>` field + `with_filament_costs` builder and passes
  the list at the existing `filament_stats_comment_block` call site.
- The export seam (`crates/slicer-runtime/src/run.rs`, beside the
  `gcode_add_line_number` / `post_process` `[host_runtime]` reads) parses
  `filament_cost` from `config_source` (slice `--config` + model-metadata
  defaults) via `extract_float_list`
  (`crates/slicer-ir/src/resolved_config.rs`). Recorded choices: a
  present-but-unparseable list is treated as unauthored (fail-closed-to-identity:
  lines omitted) matching the sibling reads' tolerance; a short list falls back
  to the first entry rather than dropping a tool (the `filament_density` rule);
  an empty density list yields no grams, so the nested guard omits the cost
  lines (canonical: `filament_density` default `0.` ⇒ weight 0 ⇒ same outcome).
- **DEV-209** records the one intended divergence (the total line's presence
  guard) with the unported clauses pointed at
  [183](./183-author-export-statistics-totals-family-and-stats-rewrite.md).

### Rule 8 — live differential against installed OrcaSlicer 2.5.1

Command (vendor-tree rig per
`docs/specs/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1`;
model `20mm_cube.obj` copied to the run dir as `cube.obj`):

```
"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0 \
  --load-settings "D:\slicerProject\pinch_n_print_cli_3\target\orca-vendor\BBL\machine\Bambu Lab X1 Carbon 0.4 nozzle.json;D:\slicerProject\pinch_n_print_cli_3\target\orca-vendor\BBL\process\0.20mm Standard @BBL X1C.json" \
  --load-filaments "<Bambu PLA Basic @BBL X1C.json | case preset>" \
  [--filament_cost … unsupported — see below] --logfile … --outputdir … cube.obj
```

Version line from the artifact: `; generated by OrcaSlicer 2.5.1`. Preset chain
flattens to `filament_density 1.26`, `filament_cost 15.99`
(`Bambu PLA Basic @base.json`). Orca's CLI rejects `--filament_cost` (`Invalid
option --filament_cost`), so override cases were run as preset deltas on the
regenerable `target/orca-vendor` tree. Port runs: `pnp_cli slice --model
resources/20mm_cube.obj --module-dir modules/core-modules
--no-default-module-paths --config <json>`. Evidence under
`C:\Users\agpen\AppData\Local\Temp\opencode\orca-179\`.

| case | Orca 2.5.1 (X1C / BBL) | port | verdict |
|---|---|---|---|
| A — unauthored cost (preset 15.99 for Orca; port: no cost key) | `[mm] = 1308.91` `[cm3] = 3.15` `[g] = 3.97` **`; filament cost = 0.06`** (3.97 × 15.99 × 0.001 = 0.0635 ✓); no `; total filament cost` (BBL gate) | A′ no cost key: `[mm] = 1409.11` `[cm3] = 3.39`, time — **no cost lines**; A″ matched values 1.26/15.99: `[g] = 4.27` `; filament cost = 0.07` (4.267 × 15.99 × 0.001 = 0.0682 ✓) | default byte-identity (A′) + formula parity (A″); grams differ across engines (extrusion estimates differ) — ratio checked in both |
| B — cost 25 | `[g] = 3.97` `; filament cost = 0.10` (3.97 × 25 × 0.001 = 0.0993 ✓) | `[g] = 4.20` `; filament cost = 0.11` `; total filament cost = 0.11` (4.2027 × 25 × 0.001 = 0.1051 ✓) | label bytes identical (`; filament cost = `); formula `weight × money/kg × 0.001` parity |
| C — cost 0 | `[g] = 3.97`, **no cost line** | `[g] = 4.20`, **no cost lines** | nested guard parity |
| D — two filament slots (costs 25/15.99, slot 1 unused) | `[mm] = 1308.91, 0.00` `[g] = 3.97, 0.00` **`; filament cost = 0.06, 0.00`** — zero slot zero-filled, not omitted | D′ two price slots `["25","0"]`, one tool extruding: `; filament cost = 0.11` `; total filament cost = 0.11` | zero-slot semantics pinned to the installed binary's final bytes (unit test `zero_cost_tool_keeps_zero_slot_and_line_stays`); port's slot count is per extruding tool vs canonical's `filaments_count` widening — **divergence, deferred to 183** |

Undifferentiated on this rig and grounded from the oracle source only (both
recorded in 183): the non-BBL positive case for `; total filament cost` (the
X1C is a BBL printer — the installed binary omits the whole totals family,
live-confirmed in case A), and a zero-**priced** tool that actually extrudes on
a multi-tool print (needs multi-material painting; the rig's single-extruder
plain cube cannot). The withdrawn multi-tool port e2e is named in
[184](./184-typed-config-resolution-rejects-real-wire-spellings.md) (item 1).

### Deferrals and divergences (Rule 9 — filed tickets, facts re-derived 2026-11-30)

- [183](./183-author-export-statistics-totals-family-and-stats-rewrite.md) —
  the `!is_bbl_printers` totals family (`; total filament used [g]` /
  `; total filament change` / `; total layers count` + the unconditional
  `; total filament cost` presence), the `is_BBL_printer` gate modelling, the
  `GCodeProcessor::process_used_filament` rewrite (widening to
  `filaments_count`), and the wipe-tower share statistics (`total_wipe_tower_*`
  — dead stats in canonical, re-derived there). Also owns the stale
  `orca-feature-gaps_29_printer-timing-emitter` precondition this change
  invalidates.
- [184](./184-typed-config-resolution-rejects-real-wire-spellings.md) — the
  `filament_cost` numeric-list rejection (`expected String value, got Int`;
  canonical `coFloats` is numeric) and the surfaced real-3MF metadata defect
  (`fan_max_speed` `expected Percent value, got String`) that blocked the
  multi-tool e2e (`pnp_cli slice --model resources/cube_4color.3mf` fails with
  zero config; `cargo xtask build-guests --check` exit `0` the same session).
- **DEV-209** — the total line's presence guard (intended: default-path
  identity), Target close: 183.

### Verification (all 2026-11-30, output tee'd to `target/test-output.log`)

- `cargo test -p slicer-gcode` — 19 binaries green (0 failed), incl.
  `--test m73` 11/11 (4 existing updated for the new parameter + 5 new cost
  cases + 2 M73 cases) with hand-derived canonical values in every cost
  assertion.
- `cargo test -p pnp-cli --test m73_progress_tdd` — 5/5 green (default
  identity, zero-omission, non-default ratio pin `cost ≈ grams × 25 × 0.001`,
  total = per-tool at one tool, Orca string-wire spelling). One test was
  written and withdrawn in-session (the four-tool real-print case) — blocked by
  184 item 1, removed rather than left red; named there for restoration.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` 0 violations; `cargo xtask check-fmt` 62/62
  (after `cargo xtask fmt` on the two touched packages); `cargo xtask
  check-test-quality --report` 0 findings; `cargo xtask build-guests --check`
  exit 0.
- Test edits made by this ticket (naming per the working rules): the four
  existing `filament_stats_comment_block` call sites in
  `crates/slicer-gcode/tests/m73.rs` gained the costs parameter (behaviour
  assertions unchanged), and one new test (`cost_lines_omitted_when_all_costs_zero`)
  was restructured mid-run to bind the block before borrowing it (compile fix,
  no assertion change).
