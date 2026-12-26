---
packet: orca-feature-gaps_19_printer-machine-power-recovery-emitter
status: superseded
superseded_by: orca-feature-gaps_27_machine-motion-limits-emitter
legacy_id: 267-printer-machine-power-recovery-emitter (P18)
backlog_source: docs/specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md
---

# Superseded: `orca-feature-gaps_19_printer-machine-power-recovery-emitter`

Superseded by [`orca-feature-gaps_27_machine-motion-limits-emitter`](../orca-feature-gaps_27_machine-motion-limits-emitter/packet.spec.md) during Phase 2 SOTA re-authoring ([ticket 215](../../specs/orca-feature-gap/issues/215-reauthor-motion-envelope-and-flow-ratios.md), drift triage [ticket 158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) rows 19 and 27).

## Why this packet was folded

Canonical `GCode::print_machine_envelope` (`OrcaSlicerDocumented/src/libslic3r/GCode.cpp`) emits the entire machine-limit header (`M201`, `M203`, `M204`, `M205`/`M566`, `M205 J`, and `M593` input shaping) as a single gated block, and two of legacy P18's four keys (`disable_m73`, `silent_mode`) are already live in `ResolvedConfig` (`crates/slicer-ir/src/resolved_config.rs`). Splitting the envelope builder across two packets created an artificial forward dependency and duplicated flavor-gate ownership.

## Key disposition table

| Key | Disposition | Current owner |
|---|---|---|
| `disable_m73` | Already live (`ResolvedConfig::disable_m73`, read in `DefaultGCodeEmitter::emit_gcode`, `crates/slicer-gcode/src/emit.rs`) | Existing code (no work) |
| `silent_mode` | Already live (`ResolvedConfig::silent_mode`, read in `EstimatorLimits::from_config`, `crates/slicer-gcode/src/estimator.rs` via `MachineLimitPair::select`) | Existing code (no work; legacy AC-N2 was false) |
| `emit_machine_limits_to_gcode` | Folded | `orca-feature-gaps_27_machine-motion-limits-emitter` |
| `enable_power_loss_recovery` | Folded (self-contained M413 step) | `orca-feature-gaps_27_machine-motion-limits-emitter` |
| `input_shaping_emit`, `input_shaping_type`, `input_shaping_freq_x`, `input_shaping_freq_y`, `input_shaping_damp_x`, `input_shaping_damp_y` | Folded per [ticket 167](../../specs/orca-feature-gap/issues/167-rule-on-input-shaping-divergence.md) (legacy draft `DIV-267-4` retired) | `orca-feature-gaps_27_machine-motion-limits-emitter` |

Legacy files (`requirements.md`, `design.md`, `task-map.md`) were removed during the two-file migration. No implementation work happens in this directory.
