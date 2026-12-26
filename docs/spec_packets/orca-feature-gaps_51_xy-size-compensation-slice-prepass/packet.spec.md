---
packet: orca-feature-gaps_51_xy-size-compensation-slice-prepass
status: superseded
superseded_by: orca-feature-gaps_49_elefant-foot-slice-postprocess
legacy_id: 305-xy-size-compensation-slice-prepass (P88)
backlog_source: docs/specs/orca-feature-gap/issues/95-author-packet-p88-quality-precision-new-contour-compensation.md
reauthored_by: docs/specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md
---

# Superseded: XY size compensation (`xy_contour_compensation`, `xy_hole_compensation`)

This packet is **superseded and absorbed** into [`orca-feature-gaps_49_elefant-foot-slice-postprocess`](../orca-feature-gaps_49_elefant-foot-slice-postprocess/packet.spec.md) (`com.core.slice-compensation` on `PrePass::SliceTransform`, ADR-0077).

## Why superseded

- Canonical `PrintObject::slice_volumes` (`OrcaSlicerDocumented/src/libslic3r/PrintObjectSlice.cpp`) couples `xy_contour_compensation` / `xy_hole_compensation` (`PrintObject::_shrink_contour_holes`) and `elefant_foot_compensation` in one pass, storing the **post-XY, pre-EFC** geometry into `lslices_elfoot_uncompensated` (`SlicedRegion.uncompensated_polygons`).
- Keeping XY compensation as a separate host built-in (`PrePass::XySizeCompensation`) contradicted [ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md) and forced redundant ordering/carrier machinery.
- Both P88 keys, their ungated kernel (`crates/slicer-core/src/algos/xy_size_compensation.rs`), their `ORCA_CONFIG_PADDING` twin deletions (`crates/slicer-gcode/src/serialize.rs`), and all acceptance criteria now live in [`orca-feature-gaps_49_elefant-foot-slice-postprocess`](../orca-feature-gaps_49_elefant-foot-slice-postprocess/packet.spec.md).

## Key disposition (redirect)

| Key | Absorbed into |
|---|---|
| `xy_contour_compensation` | `orca-feature-gaps_49_elefant-foot-slice-postprocess` (`com.core.slice-compensation`, delete padding twin) |
| `xy_hole_compensation` | `orca-feature-gaps_49_elefant-foot-slice-postprocess` (`com.core.slice-compensation`, delete padding twin) |
