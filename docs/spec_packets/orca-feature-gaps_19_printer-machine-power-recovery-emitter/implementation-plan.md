# Implementation Plan: `orca-feature-gaps_19_printer-machine-power-recovery-emitter`

No implementation steps live here. This packet is `status: superseded` and absorbed into [`orca-feature-gaps_27_machine-motion-limits-emitter`](../orca-feature-gaps_27_machine-motion-limits-emitter/implementation-plan.md).

Execute all machine-envelope (`emit_machine_limits_to_gcode`, `M201`/`M203`/`M204`/`M205`/`M566`/`M205 J`), power-loss recovery (`enable_power_loss_recovery`), and input-shaping (`input_shaping_*`) steps from `orca-feature-gaps_27_machine-motion-limits-emitter/implementation-plan.md`.
