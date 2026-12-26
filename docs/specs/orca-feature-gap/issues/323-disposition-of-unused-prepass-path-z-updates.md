# 323 — Disposition of unused `PrePass::SlicePostProcess::path_z_updates`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Rule 9 deferral from packet `orca-feature-gaps_74_z-anti-aliasing` ([228](./228-author-packet-p93-z-anti-aliasing.md)).

- **Fact (re-derived):** `crates/slicer-runtime/src/slice_postprocess_commit.rs` carries and validates `path_z_updates` without storing it (packet `60` AC-8b), and packet `74` routes ZAA through `PostPass::LayerFinalization` instead.
- **Scope:** Decide whether another non-planar feature claims `path_z_updates` or whether to retire it in `slicer:prepass-slice-postprocess@2.0.0`.

## Answer
