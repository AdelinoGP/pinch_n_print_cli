# ADR-0076 — Pattern selection is holder-only, through extension holder keys

## Status

Accepted (2026-12-02). Settled in [ticket 160](../specs/orca-feature-gap/issues/160-graduate-phase2-sota-packet-reauthoring-batches.md)
(orca-feature-gap, ruling X3, surfaced by
[ticket 158](../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md)).
Not yet implemented.

Confirms the map's Authoring Rule 4 "holder-only, always (Q3)" and extends
it to every pattern axis. Supersedes the `support_base_pattern` "master
wins, stays declared" clause of
[ticket 153](../specs/orca-feature-gap/issues/153-rule-on-questionable-canonicity-and-superseded-branch-commits.md)
and the selector design of draft packet
`orca-feature-gaps_53_support-base-pattern-holder`.

## Context

OrcaSlicer selects alternative fill algorithms with enum keys:
`sparse_infill_pattern`, `top_surface_pattern`, `bottom_surface_pattern`,
`internal_solid_infill_pattern`, `support_base_pattern`,
`support_interface_pattern` and `fuzzy_skin_noise_type`. In this port the
alternatives are separate modules, chosen through the claim seam.

Two precedents conflicted:

- **Map Rule 4 Q3 (holder-only).** The OrcaSlicer enum is never declared.
  Selection uses `*_fill_holder` / `module_overrides` alone. An imported
  `sparse_infill_pattern = gyroid` is silently dropped. A holder naming no
  loaded module fails validation
  (`validate_startup_dag_with_configured_holders`,
  `crates/slicer-scheduler/src/validation.rs`).
- **Packet 53 (enum as selector).** It keeps `support_base_pattern`
  declared (per 153) and matches holder modules by value-keyed claims
  `traditional-base-pattern:<value>`. It rejected a fifth holder key because
  adding a typed `ResolvedConfig` field changes the postcard layout frozen by
  `RegionMapIR`.

Draft packets 10, 12, 14 and 16 needed one rule.

## Decision

1. **Holder-only, on every pattern axis.** Each axis is selected only by a
   PnP holder key that names the claim-holding module. OrcaSlicer pattern
   enums are never declared, not even as host-side aliases or reject lists.
   An imported OrcaSlicer pattern value is silently dropped (ingestion
   ignores undeclared keys).
2. **New holder keys are extension keys**, not typed `ResolvedConfig`
   fields. They are registered in `HOST_RUNTIME_KEYS` and read through the
   `extensions` accessor, so the postcard layout of `RegionMapIR` stays
   frozen. The existing typed `*_fill_holder` fields are unchanged.
3. **A holder that names no loaded module, or a module that does not hold
   the claim, is a fatal startup error.** This uses the existing structured
   validation path.
4. **`support_base_pattern` is undeclared.** Packet 53 is re-authored onto
   a support base holder key (in the Phase 2 support batch).

## Consequences

- An OrcaSlicer 3MF or profile that sets a pattern enum slices with the
  port's holder defaults, not the requested pattern. This is accepted:
  the port takes no position on keys it does not implement, and a
  "recognised but unimplemented" list is a form of declaration that drifts.
- One selection model across infill, surface, support and fuzzy-skin
  axes. Packets 10, 12, 14, 16 and 53 are re-authored against it.
- Profiles that want a pattern must name a holder module.

## Alternatives considered

- **Enum as selector everywhere** (generalise packet 53). This is closest to
  canonical for imported 3MFs. It was rejected because it reverses Q3, and
  an unshipped value would abort the slice.
- **Packet 53 as a grandfathered exception.** This was the least work, but
  it was rejected because it leaves two selection models.

## Addendum — internal solid is a distinct axis

`internal_solid_infill_pattern` is its own pattern axis, independent of the
top and bottom surface patterns (canonical `group_fills` in `Fill/Fill.cpp`
selects every `stInternalSolid` surface from it). The port therefore adds a
fifth fill-role claim, `claim:internal-solid-fill`, selected by the extension
holder key `internal_solid_fill_holder` (a `HOST_RUNTIME_KEYS` row, default
`"rectilinear-infill"`, read through
`ResolvedConfig::internal_solid_fill_holder()` so the `RegionMapIR` Postcard
layout is untouched). Folding internal solid into the top/bottom holders was
coarser than canonical rather than better under Map Authoring Rule 4, and no
configuration could express canonical's three independent solid axes. Deep top
shells and the converted-island bucket now follow
`internal_solid_fill_holder`; exposed surfaces keep `top_fill_holder` /
`bottom_fill_holder`.

## Addendum — amendment to Decision 1: pattern axes versus holder parameters

Decision 1's prohibition reads on **pattern-axis** keys — the ones whose
values name a fill algorithm (`sparse_infill_pattern`,
`top_surface_pattern`, `bottom_surface_pattern`,
`internal_solid_infill_pattern`, the support and fuzzy-skin pattern keys).
Packet 14's surface work stays inside that prohibition: the surface axis ships
as holders for eight of canonical's nine values (`rectilinear-infill`,
`monotonic-infill`, and the six packet-14 surface fillers), with
`spiralinset` on [ticket 258](../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md),
and no surface pattern key is declared, aliased or reject-listed.

`center_of_surface_pattern` is **not** a pattern axis, so declaring it does not
breach Decision 1. It selects an **origin mode** — which bounding box a
plane-path generator is centred on — inside one module family, not which
algorithm runs. Its values name origins (`each_surface` / `each_model` /
`each_assembly`), not patterns, and it is a parameter of a holder's behaviour
exactly like the already-declared `resolution` (`classic-perimeters.toml`) or
packet 12's `solid_infill_direction`, neither of which selects a fill
algorithm. This is a clarification of Decision 1's scope, not an exception to
it. The boundary a future reader can apply: a key is a pattern axis iff its
value selects which fill algorithm a role runs; a key that tunes a single
algorithm's geometry is not.
