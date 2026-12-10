# 253 — Verify packet 61's `Layer::SupportPostProcess` same-stage `SupportIR` cycle

Type: task
Status: open
Assignee: —
Blocked by: —
Map: ../map.md

## Question

Filed by [212](./212-reauthor-infill-holders.md) (surfaced while authoring packet 63, 2026-12-08; not yet verified against packet 61's text).

Packet 63 found that two modules on one stage that both read and write the same IR get `EdgeReason::IrWriteRead` edges in both directions and the loader fails with `LiveModuleLoadError::Cycle`; `requires` does not break it. Packet 63 therefore joins packet 60's same-stage self-cycle exemption for `Layer::InfillPostProcess` / `InfillIR`. Draft packet `orca-feature-gaps_61_honeycomb-support-body-holder` puts `support-linker` and `support-surface-ironing` on `Layer::SupportPostProcess`, both reading and writing `SupportIR`. Verify whether packet 61 hits the same cycle and, if so, amend it to take the same exemption (or another ordering mechanism) before it is `/swarm`ed.

## Answer
