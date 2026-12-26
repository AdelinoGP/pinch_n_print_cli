# 282 — Host-export `filename_format` template expansion in `pnp_cli`

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [216](./216-reauthor-gcode-output-and-postprocessing.md) under Authoring Rule 9 (2026-12-25).

Canonical `Print::output_filename` / `PrintBase::output_filename` (`Print.cpp`, `PrintBase.cpp`) own `filename_format` (`coString`), while `Cmd::Slice` (`crates/pnp-cli/src/main.rs`) writes strictly `--output <PATH>` or stdout. Decide whether absent `--output` keeps stdout or opts into `filename_format`, then expand placeholders in `pnp_cli` / host-export.

## Answer
