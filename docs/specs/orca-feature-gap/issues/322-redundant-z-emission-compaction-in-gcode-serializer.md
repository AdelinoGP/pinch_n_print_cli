# 322 — Redundant-`Z` emission compaction in `crates/slicer-gcode/src/serialize.rs`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_74_z-anti-aliasing` ([228](./228-author-packet-p93-z-anti-aliasing.md)).

- **Fact (re-derived):** Canonical `GCodeWriter.cpp::GCodeWriter::extrude_to_xyz` omits `Z` on consecutive `G1` moves when quantized Z is unchanged; `crates/slicer-gcode/src/serialize.rs` emits `Z` whenever `GCodeCommand::Move.z` is `Some(_)`. Functionally equivalent for firmware, slightly larger G-code on ZAA prints.
- **Scope:** Track last quantized Z in the G-code serializer to suppress redundant `Z` tokens without altering default output semantics.

## Answer
