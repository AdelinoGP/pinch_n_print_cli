# 183 — Port canonical's export-statistics totals family and the `GCodeProcessor` stats rewrite

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Carry the canonical export-statistics machinery that
[179](./179-implement-filament-cost-statistics.md) deliberately deferred
(Authoring Rule 9 — these are its named non-borrows and known divergences, with
facts re-derived 2026-11-30 at filing time):

1. **The `!is_bbl_printers` totals family.** Canonical `GCode::_do_export`
   (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`, cited by
   function, never line) writes four total lines inside `if (!is_bbl_printers)`
   (`const bool is_bbl_printers = print.is_BBL_printer();` at the top of
   `_do_export`; `Print::is_BBL_printer` returns `m_isBBLPrinter`,
   `Print.hpp`): `; total filament used [g] = `, `; total filament cost = `,
   `; total filament change = ` (only when `total_toolchanges > 0`) and
   `; total layers count = `. The port ships **none** of them. Ticket 179
   added only `; total filament cost = `, gated on its per-tool line's nested
   guard (canonical writes it unconditionally within the family), so default
   output stays byte-identical. Landing the family means deciding the
   printer-vendor gate (`is_BBL_printer`) for this tree (re-derived fact: the
   port has no printer-vendor model at the stats seam; `printer_model` is an
   untyped `HOST_RUNTIME_KEYS` string row, `crates/slicer-ir/src/resolved_config.rs`),
   emitting the three sibling lines, and reconciling line order with the
   per-tool block (`filament_stats_comment_block`,
   `crates/slicer-gcode/src/m73.rs`).
   Live-diff evidence (installed `orca-slicer.exe` 2.5.1, BBL X1C rig,
   2026-11-30): the family is **absent** on a BBL printer, `; total filament
   cost` included — the gate is live in the installed binary. The non-BBL
   positive case is undifferentiated on this rig (no non-BBL vendor tree
   prepared; `target/orca-vendor` covers BBL only).

2. **The `GCodeProcessor` stats rewrite.** Canonical's final file bytes for the
   six masked lines (`PrintStatistics::*Mask` in `Print.cpp`:
   `; filament used [mm]/[cm3]/[g] =`, `; filament cost =`,
   `; total filament used [g] =`, `; total filament cost =`) are written by
   `GCodeProcessor::run_post_process` → `process_used_filament`
   (`GCode/GCodeProcessor.cpp`), which recomputes per-tool values from
   `total_volumes_per_extruder` and rewrites each present line to exactly
   `filaments_count` (`filament_diameter.values.size()`) values with **no
   zero-suppression** (`process_tag`). A line omitted at emission cannot be
   resurrected. The port emits its block once
   (`filament_stats_comment_block`) with one value per extruding tool (zero
   slots kept for unpriced extruding tools). Live-diff fact: Orca case D
   (two filament slots, one printing) emits `; filament cost = 0.06, 0.00` —
   the unused slot is zero-filled, not omitted. Porting the rewrite means
   choosing slot semantics (extruding tools vs `filaments_count` widening).

3. **Wipe-tower share attribution.** Canonical
   `DoExport::update_print_stats_and_format_filament_stats` folds
   `wipe_tower_data.used_filament[id] * 2.4052f` (1.75 mm cross-section) into
   each extruder's volume and charges `total_wipe_tower_cost`
   (`(extruded_volume − extruder.extruded_volume()) × density × 0.001 × cost ×
   0.001`). Re-derived fact: neither `PrintStatistics::total_wipe_tower_cost`
   nor `total_wipe_tower_filament` is ever written to the file; the only reader
   of `total_wipe_tower_filament` (`total_g_wipe_tower` in
   `GCodeProcessor::run_post_process`) is dead, and the field receives a
   **length in mm** despite its "Wipe tower volume" label. The port's
   `PrintEstimate` already counts every extruding move per tool
   (`crates/slicer-gcode/src/estimator.rs`), so per-tool totals are
   equivalent-in-spirit; the split statistics are unported.

4. **Draft packet interplay.** `docs/spec_packets/orca-feature-gaps_29_printer-timing-emitter/`
   (`status: draft`) preconditions on "`filament_stats_comment_block` still
   emits only filament + time lines" and plans a PnP-invented `; printer cost =`
   line in the same block. Ticket 179's cost lines make that precondition
   stale: the packet's activation must re-derive the block layout and its
   label decision (its own `DEV-175(b)` note flagged the label as invented).

### What to do

Re-derive each clause against the oracle and the installed binary at claim
time (Authoring Rule 8), implement under the map's Authoring Rules, and run
the live differential per Rule 8 (the non-BBL case needs a non-BBL machine
preset — `prepare_orca_vendor.ps1`
(`docs/specs/perf-vs-orca/evidence/orca-rig-repair/`) is BBL-focused; extending
it is part of this ticket's rig work). Decisions this ticket owns: the
`is_BBL_printer` port gate, the totals' presence guards (canonical is
unconditional within the family — reconciling that with the port's default
byte-identity convention is a ruling to take), slot-count semantics
(extruding tools vs filament slots), and whether the sibling
`; total filament used [g]` / `; total filament change` / `; total layers
count` lines land together.
