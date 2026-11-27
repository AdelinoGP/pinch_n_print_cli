# 170 — Author packet — honeycomb traditional support body holder

Type: task
Status: open
Assignee: —
Blocked by: — (packet `orca-feature-gaps_53_support-base-pattern-holder` supplies the seam; wait for its implementation before `/swarm`)
Map: ../map.md

## Question

Author the honeycomb body-holder packet against the
`traditional-base-pattern:<value>` seam authored by
[135](./135-author-packet-support-base-pattern-holder.md) and
[`orca-feature-gaps_53_support-base-pattern-holder`](../../../spec_packets/orca-feature-gaps_53_support-base-pattern-holder/packet.spec.md).

Canonical `FillHoneycomb::_fill_surface_single` (`Fill/FillHoneycomb.cpp`) is the
only traditional support base pattern whose filler class differs from the line
filler. It emits open hex-wall polylines at cell pitch `spacing / density` (for
support: `support_base_pattern_spacing + flow spacing`), with no previous-layer
anchoring. The `_layer_angle` `idx % 3` 60° rotation is inert for support
because the support path never sets `Fill::layer_id`, so every support layer
uses the externally supplied `filler->angle`.

The packet must:

- Add a `Layer::Support` module holding
  `support-family:traditional` + `traditional-base-pattern:honeycomb` and
  **not** `support-generator`, exactly like the two holders in packet 53.
- Reuse `slicer_core::support_fill` where the hex kernel does not fit; add a
  hex-cell kernel where it does not, with closed/open path semantics matching
  canonical (open wall polylines, not closed loops).
- Include a non-default invariant test (hex cell pitch, open polylines, paths
  clipped to the plan body region), spacing through the filler, and no
  declaration-only disposition.
- Declare no `support_base_pattern` config key (holder-only, Q3); the existing
  planner declaration stays.
- Record the canonical evidence by function name, never line number.

## Constraints

- Use `/spec-packet-generator`; two-file layout, `docs/22_test_quality.md`,
  Authoring Rules 1–6.
- Packet number is the next free `orca-feature-gaps_NN` at claim time.
- ADR-0059 Ruling 5, as added by packet 53, is the governing claim contract.
- Do not add a tree/organic lightning holder; that is a separate family feature.

## Resolved when

The honeycomb holder packet is authored, preflighted, linked from this ticket
and the map, and its implementation plan names the hex kernel plus its
non-default invariant tests. `/swarm` waits for packet 53 to land.
