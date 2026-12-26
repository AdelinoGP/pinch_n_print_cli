---
packet: orca-feature-gaps_02_prime-tower-geometry-keys
status: superseded
superseded_by: orca-feature-gaps_20_prime-tower-body-parity
legacy_id: 254a-prime-tower-geometry-keys (P02)
---

# Superseded: prime-tower-geometry-keys

This draft packet was folded into [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) by ticket [209](../../specs/orca-feature-gap/issues/209-reauthor-prime-tower-stack.md) (Phase 2 batch P1).

Per the `map.md` prime-tower ruling, `prime_tower_infill_gap`, `prime_tower_brim_width`, `prime_tower_enable_framework`, and the `layer_height` co-declaration must not be declared ahead of the prime-tower body. All four keys, the per-layer depth model, the first-layer brim builder, the framework uniformity pass, the `ORCA_CONFIG_PADDING` twin deletion for `prime_tower_brim_width`, and the widened bed-bounds validation now live in `orca-feature-gaps_20_prime-tower-body-parity`.

Housekeeping note: the orchestrating commit may `git rm -r docs/spec_packets/orca-feature-gaps_02_prime-tower-geometry-keys` once references are updated in `docs/specs/orca-feature-gap/map.md`.
