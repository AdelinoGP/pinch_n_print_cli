---
packet: orca-feature-gaps_32_seam-slope-wipe-emitter
status: superseded
superseded_by: orca-feature-gaps_31_seam-scarf-joint-emitter
---

# Superseded: seam slope and loop wipe emitter (merged into packet 31)

## Goal

Tombstone preserving packet number `32` (`legacy_id: 286-seam-slope-wipe-emitter`, P53). Every key and behaviour previously planned here is merged into [`orca-feature-gaps_31_seam-scarf-joint-emitter`](../orca-feature-gaps_31_seam-scarf-joint-emitter/packet.spec.md) per ticket `214` and triage row `32` in `docs/specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md`.

## Key disposition crosswalk (zero dropped keys)

| Key | Disposition |
| --- | --- |
| `seam_slope_type` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` (canonical master gate replacing viewer-only `has_scarf_joint_seam`) |
| `seam_slope_start_height` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` |
| `seam_slope_entire_loop` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` |
| `seam_slope_min_length` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` |
| `seam_slope_steps` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` |
| `seam_slope_inner_walls` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` |
| `wipe_before_external_loop` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` |
| `wipe_on_loops` | Merged into `orca-feature-gaps_31_seam-scarf-joint-emitter` (note: live `ORCA_CONFIG_PADDING` row is `"0"`, not `"1"` as the legacy draft claimed) |
