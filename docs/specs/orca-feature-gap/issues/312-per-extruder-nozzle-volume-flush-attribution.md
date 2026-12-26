# 312 — Implement per-extruder `nozzle_volume` flush-attribution tracking (and scope Elegoo `M6211`)

Type: task
Status: open
Assignee: —
Blocked by: — (ADR-0075 / packet 54 implemented)
Map: ../map.md

## Question

Filed by [137](./137-author-packet-p34-nozzle-keys-refiled.md) (pkt 69) under Authoring Rules 1 and 9 (2026-12-26).

`nozzle_volume` (`coFloats`, per-extruder vector, default `{0.0}`) is live in canonical via three post-export statistics consumers (`GCodeProcessor::process_G1`, `process_VG1`, and Elegoo-gated `process_elegoo_M6211`, all reading `m_remaining_volume` reset in `process_filaments`) with zero emitted-G-code effect. Either build per-filament flush-attribution statistics in `slicer-gcode`/`estimator.rs` + `slice_stats` (and scope Elegoo `M6211`), or rule out of scope with human sign-off.

## Answer
