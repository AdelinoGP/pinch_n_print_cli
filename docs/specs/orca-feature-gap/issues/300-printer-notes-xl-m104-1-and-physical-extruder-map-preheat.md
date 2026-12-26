# 300 — Prusa XL `M104.1` dual-cache preheat (`printer_notes`) and `physical_extruder_map` remapping

Type: task
Status: open
Assignee: —
Blocked by: — (after `orca-feature-gaps_71_multimaterial-ooze-prevention` lands)
Map: ../map.md

## Question

Filed by [139](./139-author-packet-p42-ooze-prevention-refiled.md) under Authoring Rule 9 (2026-12-26).

1. `printer_notes` / `is_XL_printer` (`PrintConfig.cpp`) + `M104.1 T<n> P<normal_s> [Q<stealth_s>] S<temp>` dual-mode time estimation (`GCodeProcessor.cpp::post_process`).
2. `physical_extruder_map` (`PrintConfig.cpp::init_fff_params`) tool-number remapping in `crates/slicer-gcode/src/ooze.rs`.

## Answer
