# 176 — Implement filament soluble / support classification for purge decisions (direct)

Type: task
Status: open
Assignee: —
Blocked by: 171 (packet 54 supplies the per-tool view; 122's packet `orca-feature-gaps_20_prime-tower-body-parity` must land for the tower toolchange consumer; 125 resolved 2026-11-27 as ADR-0075)
Map: ../map.md

## Question

Implement **directly** the two per-filament classification keys graduated by
[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)
(2026-11-27):

`filament_soluble`, `filament_is_support`

### Canonical grounding (oracle `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`; re-derive the path at point of use)

Both are `coBools`, indexed by filament/extruder, and are read by the same three
decision families:

- **Wipe tower** — `WipeTower2::set_extruder` copies them into
  `m_filpar[idx].is_soluble` / `.is_support`;
  `WipeTower2::first_toolchange_to_nonsoluble_nonsupport` picks the toolchange
  whose incoming filament may print the tower's shell/finish extrusions
  (soluble/support filaments bond poorly); `WipeTower` has the same
  `first_toolchange_to_nonsoluble_nonsupport` / `is_soluble` / `is_support`
  logic.
- **Purge/flush skip** — `GCode::process_layer`'s purge path and
  `WipeTowerIntegration::append_tcr2` (`GCode.cpp`) skip or shorten purges when
  the outgoing/incoming filament is soluble/support (`GCode.cpp`'s
  `filament_soluble` / `filament_is_support` reads around the
  `dontcare_extruder` logic).
- **Support interface** — `SupportParameters` treats a soluble
  `support_interface_filament` as the zero-gap soluble-interface case.
- `ToolOrdering` also reads both in its tower ordering / wipe-volume decisions.

### Tree state (re-derive at claim time)

- Zero occurrences of both keys under `crates/` / `modules/`.
- The tower is a purge-only `PostPass::LayerFinalization` module; packet
  `orca-feature-gaps_20_prime-tower-body-parity` (authored under ticket 122) builds the body and
  the `first_toolchange_to_nonsoluble_nonsupport` selection — land this ticket
  after (or with) that packet.
- Support tool routing exists: `parse_support_tool_selection` /
  `SupportToolSelection` (`crates/slicer-runtime/src/run.rs`) already route
  `support_filament` / `support_interface_filament` (ticket 38's finding); the
  soluble classification is not modelled.

### Implementation notes

- Declare both keys with `vector_scope = tool` (packet 54) and read them
  through the tower's per-tool view (`config-view.for-tool`) or the host's
  `tool_configs` — whichever side owns the decision point after 307 lands.
  A `PostPass` module can call `host-services`; use that, do not hardcode.
- Primary AC: a soluble support-interface filament is not chosen to print the
  tower shell when a non-soluble/non-support alternative exists on the layer.
  Secondary AC: the purge skip for a soluble/support tool changes the emitted
  purge path set at a non-default value.
- The support-interface consumer (soluble interface → zero-gap) may be a
  separate support-planner change; if so, record it as a follow-on in the
  answer rather than half-wiring it here. The keys are still covered by the
  tower/purge decision points.
- Defaults (both false) must be byte-identical to today.

Resolved when both keys drive non-default purge/tower-selection behaviour with
tests, or the claim-time re-size re-files the work with the reason.

## Answer
