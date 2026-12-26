# 277 — Counterbore `chbFilled` upper-layer solid-support & `make_perimeters` recovery parity

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters` lands)
Map: ../map.md

## Question

Filed by [217](./217-reauthor-shell-prepass-and-slice-compensation.md) under Authoring Rule 9 (2026-12-25).

Canonical `PrintObject::detect_surfaces_type` (`PrintObject.cpp`) counts `chbFilled` sacrificial fill as solid support for layers above, and `Layer::make_perimeters` (`Layer.cpp`) recovers extra fill after region merging. Evaluate whether `PrePass::ShellClassification` / `region_partition.rs` need a follow-up pass so layers above a `sacrificiallayer` counterbore do not treat it as unsupported air.

## Answer
