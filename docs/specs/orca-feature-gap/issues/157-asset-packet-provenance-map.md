# Asset — Packet provenance map (ticket 157)

Produced by [157 — Rename the 52 draft packets to `orca-feature-gaps_01`–`52`
and record legacy provenance](./157-rename-draft-packets-to-orca-feature-gaps-prefix.md)
on 2026-11-30, from `HEAD 1bd16ba9` plus the ticket's claim edit.

Every directory under `docs/spec_packets/` is now named
`<prefix>_<NN>_<slug>/` (`docs/spec_packets/README.md`). The 52 legacy draft
packets were moved with `git mv`, so each keeps its file history. Numbers
`01`–`52` are assigned in **queue order** (the `P##` slots of
[05 — packet list](./05-asset-packet-list.md)); a split pair keeps its
`a`/`b` order as consecutive numbers, and `307-prime-tower-body-parity`
(dissolved `P22` + `P24`) sits at `P22+P24`'s queue position, after the
prime-tower stack it builds on (`254a → 254b → 255 → 307`, now `02 → 03 → 04 →
20`).

`orca-feature-gaps_53` (support base-pattern holder) and `_54` (two-tier
Extruder/Tool model) were allocated before this rename and keep their numbers.
The next free number for this prefix is re-derived from disk at the next
authoring session; do not trust a number recorded in this asset.

Each moved `packet.spec.md` records the same mapping in front matter:

```yaml
packet: orca-feature-gaps_<NN>_<slug>
legacy_id: <old dir id> (<P##>)
```

## Mapping — legacy dir ↔ queue slot ↔ new dir

| New directory | Legacy directory | Queue slot |
|---|---|---|
| `orca-feature-gaps_01_part-cooling-fan-scale-and-cooling-keys` | `253-part-cooling-fan-scale-and-cooling-keys` | P01 |
| `orca-feature-gaps_02_prime-tower-geometry-keys` | `254a-prime-tower-geometry-keys` | P02 |
| `orca-feature-gaps_03_prime-tower-interface-and-ramming` | `254b-prime-tower-interface-and-ramming` | P02 |
| `orca-feature-gaps_04_wipe-tower-geometry-keys` | `255-wipe-tower-geometry-keys` | P03 |
| `orca-feature-gaps_05_wipe-tower-bed-exclude-area` | `256-wipe-tower-bed-exclude-area` | P04 |
| `orca-feature-gaps_06_brim-type-and-object-gap` | `257a-brim-type-and-object-gap` | P05 |
| `orca-feature-gaps_07_brim-ears` | `257b-brim-ears` | P05 |
| `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` | `258-skirt-type-and-draft-shield-keys` | P06 |
| `orca-feature-gaps_09_fuzzy-skin-gate-and-mode-keys` | `259a-fuzzy-skin-gate-and-mode-keys` | P07 |
| `orca-feature-gaps_10_fuzzy-skin-noise-modules` | `259b-fuzzy-skin-noise-modules` | P07 |
| `orca-feature-gaps_11_infill-angle-and-multiline-keys` | `262a-infill-angle-and-multiline-keys` | P08 |
| `orca-feature-gaps_12_infill-pattern-holder-mapping` | `262b-infill-pattern-holder-mapping` | P08 |
| `orca-feature-gaps_13_infill-pattern-specific-keys` | `263-infill-pattern-specific-keys` | P09 |
| `orca-feature-gaps_14_top-bottom-surface-keys` | `264-top-bottom-surface-keys` | P10 |
| `orca-feature-gaps_15_support-interface-spacing-and-loops` | `260a-support-interface-spacing-and-loops` | P11 |
| `orca-feature-gaps_16_support-interface-fill-claim-holders` | `260b-support-interface-fill-claim-holders` | P11 |
| `orca-feature-gaps_17_support-support-keys` | `265-support-support-keys` | P13 |
| `orca-feature-gaps_18_top-surface-ironing-keys` | `266-top-surface-ironing-keys` | P14 |
| `orca-feature-gaps_19_printer-machine-power-recovery-emitter` | `267-printer-machine-power-recovery-emitter` | P18 |
| `orca-feature-gaps_20_prime-tower-body-parity` | `307-prime-tower-body-parity` | P22+P24 |
| `orca-feature-gaps_21_top-fill-order-and-calibration-order` | `275-top-fill-order-and-calibration-order` | P26 |
| `orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter` | `276-retraction-toolchange-restart-lift-emitter` | P36 |
| `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter` | `277-retraction-wipe-travel-firmware-emitter` | P37 |
| `orca-feature-gaps_24_gcode-output-emitter-modes` | `278-gcode-output-emitter-modes` | P44 |
| `orca-feature-gaps_25_spiral-vase-modes` | `279-spiral-vase-modes` | P44 |
| `orca-feature-gaps_26_bed-mesh-adaptive-placeholders` | `280-bed-mesh-adaptive-placeholders` | P46 |
| `orca-feature-gaps_27_machine-motion-limits-emitter` | `281-machine-motion-limits-emitter` | P47 |
| `orca-feature-gaps_28_resonance-avoidance-emitter` | `282-resonance-avoidance-emitter` | P48 |
| `orca-feature-gaps_29_printer-timing-emitter` | `283-printer-timing-emitter` | P49 |
| `orca-feature-gaps_30_quality-precision-emitter` | `284-quality-precision-emitter` | P51 |
| `orca-feature-gaps_31_seam-scarf-joint-emitter` | `285-seam-scarf-joint-emitter` | P52 |
| `orca-feature-gaps_32_seam-slope-wipe-emitter` | `286-seam-slope-wipe-emitter` | P53 |
| `orca-feature-gaps_33_walls-flow-ratios-emitter` | `287-walls-flow-ratios-emitter` | P54 |
| `orca-feature-gaps_34_walls-flow-compensation-emitter` | `288-walls-flow-compensation-emitter` | P55 |
| `orca-feature-gaps_35_speed-acceleration-emitter` | `289-speed-acceleration-emitter` | P56 |
| `orca-feature-gaps_36_speed-advanced-emitter` | `290-speed-advanced-emitter` | P57 |
| `orca-feature-gaps_37_slow-down-layers-initial-layer-speed` | `291-slow-down-layers-initial-layer-speed` | P58 |
| `orca-feature-gaps_38_speed-jerk-xy-emitter` | `292-speed-jerk-xy-emitter` | P59 |
| `orca-feature-gaps_39_speed-other-layers-emitter` | `293-speed-other-layers-emitter` | P60 |
| `orca-feature-gaps_40_flush-into-purge-reuse-wipe-tower` | `294-flush-into-purge-reuse-wipe-tower` | P65 |
| `orca-feature-gaps_41_print-sequence-tool-ordering` | `295-print-sequence-tool-ordering` | P66 |
| `orca-feature-gaps_42_slicing-mode-prepass` | `296-slicing-mode-prepass` | P69 |
| `orca-feature-gaps_43_conical-overhang-slice-prepass` | `297-conical-overhang-slice-prepass` | P71 |
| `orca-feature-gaps_44_organic-tree-support-keys` | `298-organic-tree-support-keys` | P72 |
| `orca-feature-gaps_45_object-level-shell-infill-planning` | `299-object-level-shell-infill-planning` | P73 |
| `orca-feature-gaps_46_top-bottom-shell-thickness` | `300-top-bottom-shell-thickness` | P74 |
| `orca-feature-gaps_47_interface-shells-classic-perimeters` | `301-interface-shells-classic-perimeters` | P76 |
| `orca-feature-gaps_48_bridge-angle-counterbore-classic-perimeters` | `302-bridge-angle-counterbore-classic-perimeters` | P77 |
| `orca-feature-gaps_49_elefant-foot-slice-postprocess` | `303-elefant-foot-slice-postprocess` | P86 |
| `orca-feature-gaps_50_polyhole-slice-prepass` | `304-polyhole-slice-prepass` | P87 |
| `orca-feature-gaps_51_xy-size-compensation-slice-prepass` | `305-xy-size-compensation-slice-prepass` | P88 |
| `orca-feature-gaps_52_interlocking-beams-slice-postprocess` | `306-interlocking-beams-slice-postprocess` | P89 |

## Notes

- `docs/spec_packets/_OLD/253-build-guests-incremental-and-shared-target.md`
  and `_OLD/254-exact-perimeter-spatial-queries.md` are archived master
  artifacts, not queue packets; they were **not** renamed or touched. The
  numeric collision that motivated this ticket is gone because no queue
  directory uses a bare number any more.
- Body prose in the moved 5-file packets is unchanged (Phase 2 owns the
  2-file SOTA rewrite). Full directory names in prose and relative links were
  rewritten to the new names; abbreviated legacy shorthand and bare packet
  numbers (e.g. `254a`) remain in bodies as historical language and are
  resolved by this table.
- Packet `orca-feature-gaps_20_prime-tower-body-parity` consumed queue slots
  P22 + P24 and depends on `_02`, `_03` and `_04`; its number is after all
  three.
