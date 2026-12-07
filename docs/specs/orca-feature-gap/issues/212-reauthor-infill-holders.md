# 212 — Re-author infill holders and pattern keys (packets 11(b), 12, 13, 14(b), 21)

Type: task
Status: open
Assignee: —
Blocked by: 159 (resolved 2026-12-02) — **unblocked; on the frontier (pushed 2026-12-07)**
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6, 8, 9 + `docs/22_test_quality.md`.
Map: ../map.md

## Question

Graduated by [160](./160-graduate-phase2-sota-packet-reauthoring-batches.md)
(Phase 2 batch P4). Every pattern axis is **holder-only**
([ADR-0076](../../../adr/0076-pattern-selection-is-holder-only-via-extension-keys.md)).
No `*_pattern` → holder mapping and no reject lists. New holder keys are
`HOST_RUNTIME_KEYS` extensions.

- **`_11(b)`.** `fill_multiline` + `align_infill_direction_to_model`. A
  host-published `model_rotation_deg` must be in `HOST_RUNTIME_KEYS`.
  (`_11(a)` is direct implementation, in ticket 221.)
- **`_12`.** Split into three:
  - (a) crosshatch/monotonic holders;
  - (b) `infill-gap-fill` + `gap_fill_target`;
  - (c) narrow-solid detection.
  Re-check internal-solid → `claim:top-fill` after 127.
- **`_13`.** `skin_infill_density` as `percent`. `*_line_width` as
  `float_or_percent` + `base_key = "nozzle_diameter"`. Locked-zag declares
  `infill_shift_step` (see X2 in ticket 182).
- **`_14(b)`.** The six center/surface fillers, holder-only. (`_14(a)`, the
  density keys, is direct implementation in ticket 221.)
- **`_21`.** Fill-order keys as `enum`. Verify `"1"` bool ingestion.

Drift: [158 asset](./158-asset-packet-drift-triage.md), rows 11–14 and 21.

- **Folded from [165](./165-audit-post-snapshot-upstream-additions.md) (2026-12-04):** add `center_of_surface_pattern` (`_14(b)`/`_21` plane-path holders), `separated_infills`, and `sparse_infill_smooth_factor`; `top_surface_fill_order` & `bottom_surface_fill_order` reconciled in `04`/`05`.

## Answer
