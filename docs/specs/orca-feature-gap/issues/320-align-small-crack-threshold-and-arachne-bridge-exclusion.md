# 320 — Align Pass-1 `small_crack_threshold` cleanup and `D-152-TOP-AREA-SOURCE` bridge exclusion on ledge surfaces

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_73_top-surface-expansion` ([231](./231-author-packet-p94-top-surface-expansion.md)).

- **Fact (re-derived):**
  1. `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` (`PrintObject::detect_surfaces_type`) runs `small_crack_threshold` top/bottom cleanup before `top_surface_expansion`; `crates/slicer-runtime/src/slice_postprocess_prepass.rs` has no `small_crack_threshold` pass.
  2. `OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.cpp` (`PerimeterGenerator::process_arachne`) subtracts `current_slices_bridges` from `top_expolygons` before `clip_inner_walls_over_top`; `modules/core-modules/arachne-perimeters/src/lib.rs` skips bridge exclusion (tracked as `D-152-TOP-AREA-SOURCE` in `docs/DEVIATION_LOG.md`).
- **Scope:** Follow up if packet `73`'s Rule 8 live differential reveals parity divergence on bridge-adjacent ledges or thin-crack top surfaces; close as matched/accepted or port cleanup + bridge exclusion and update `D-152-TOP-AREA-SOURCE`.

## Answer
