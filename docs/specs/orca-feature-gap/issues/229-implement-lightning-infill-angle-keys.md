# 229 — Implement `lightning_*_angle` config keys in `lightning-infill` (direct)

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [165](./165-audit-post-snapshot-upstream-additions.md) (see [165 asset](./165-asset-post-snapshot-upstream-additions.md)).

Wire the three post-snapshot Lightning infill angle keys directly into `modules/core-modules/lightning-infill` (Tier A plumbing — `modules/core-modules/lightning-infill/src/kernel/generator.rs` already implements all three parameters with a `// [FWD]` hook!):

| Key | Canonical Type | Default | Canonical Read Site (`OrcaSlicerDocumented` `3e1daccd`) |
|---|---|---|---|
| `lightning_overhang_angle` | `coFloat` | `45.0` | `Fill/Lightning/Generator.cpp::Generator::Generator` |
| `lightning_prune_angle` | `coFloat` | `45.0` | `Fill/Lightning/Generator.cpp::Generator::Generator` |
| `lightning_straightening_angle` | `coFloat` | `45.0` | `Fill/Lightning/Generator.cpp::Generator::Generator` |

### Constraints & Acceptance

- Declare all three keys in `modules/core-modules/lightning-infill/lightning-infill.toml` with canonical bounds (re-verify in `PrintConfig.cpp::init_fff_params`) and thread them through `PlannerScalars` (`modules/core-modules/lightning-infill/src/planning_input.rs`) into `generator.rs`.
- Default `45.0` stays byte-identical; non-default values (e.g. `30.0`, `60.0`) demonstrably alter lightning tree branching geometry.
- **Rule 8 live differential** against installed `orca-slicer.exe` on a synthetic cube with `sparse_infill_pattern=lightning`.

## Answer
