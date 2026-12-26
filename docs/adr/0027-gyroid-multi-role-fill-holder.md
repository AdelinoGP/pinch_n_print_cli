# ADR-0027 — PnP Gyroid-Infill Is Multi-Role (Can Fill Top/Bottom/Bridge); OrcaSlicer's Is Sparse-Only

## Status

Accepted. Landed via packet `135_gyroid-raw-emit` (closed 2026-07-19): the
manifest gains the three solid claims, defaults stay rectilinear, and the
deliberate divergence is recorded in `docs/DEVIATION_LOG.md`.

## Context

OrcaSlicer uses gyroid for **sparse infill only** (`src/libslic3r/Fill/Fill.cpp`).
Top, bottom, and internal-solid shells use a separate pattern (default
`ipMonotonic` or `ipRectilinear`, selected via `top_surface_pattern` /
`bottom_surface_pattern` / `internal_solid_infill_pattern` at `Fill.cpp`).
Bridge areas use bridge-flow rectilinear. The gyroid wave geometry is not
applied to solid shells.

The PnP `gyroid-infill` module's `emit_polys` block in `modules/core-modules/gyroid-infill/src/lib.rs` contains an
`emit_polys` block that emits gyroid waves for **all four** fill roles: sparse,
top solid, bottom solid, and bridge. However, the module's manifest
(`gyroid-infill.toml`) declares **only `claim:sparse-fill`**. Because
`SliceRegionView::should_emit(role)` (crates/slicer-sdk/src/views.rs)
gates emission on the held-claim set, and the manifest only claims sparse, the
top/bottom/bridge emission code is **dead** — `should_emit(TopSolidInfill)` etc.
return `false` at runtime. The host's per-role fill-holder dispatch
(`ResolvedConfig.{top,bottom,bridge}_fill_holder`, all defaulting to
`"rectilinear-infill"` per `crates/slicer-ir/src/resolved_config.rs`)
routes solid shells to rectilinear-infill, never to gyroid.

So as of 2026-07-01, gyroid-infill emits only sparse — matching OrcaSlicer's
behavior — but the code contains dormant multi-role emission that cannot fire.

A grilling session (2026-07-01) surfaced this contradiction. The project owner
chose to make the multi-role emission **real**: add the three solid claims to
the manifest so a user who sets `top_fill_holder = "gyroid-infill"` (etc.)
actually gets gyroid waves for solid shells. This is a deliberate user-option
divergence from OrcaSlicer, not a port bug.

## Decision

1. **`gyroid-infill.toml` gains three claims** in addition to `claim:sparse-fill`:
   - `claim:top-fill`
   - `claim:bottom-fill`
   - `claim:bridge-fill`
   
   The manifest's `claims.holds` list becomes all four. This makes the existing
   top/bottom/bridge emission code in `modules/core-modules/gyroid-infill/src/lib.rs` actually fire when
   the user configures the module as the holder for those roles.

2. **The user opts in via fill-holder config.** The default config keeps
   `top_fill_holder` / `bottom_fill_holder` / `bridge_fill_holder` =
   `"rectilinear-infill"`, so default behavior is unchanged (gyroid sparse
   only, matching OrcaSlicer). A user who wants gyroid solid shells sets:
   ```json
   { "top_fill_holder": "gyroid-infill",
     "bottom_fill_holder": "gyroid-infill",
     "bridge_fill_holder": "gyroid-infill" }
   ```
   and the module's emission code fires for those roles.

3. **The existing `emit_polys` block stays** (it is already correct for the
   multi-role case; it was just unreachable). No new emission code is needed.
   The `solid_fill_role` mapping (depth-0 = exposed Top/BottomSolidInfill,
   deeper = InternalSolidInfill) already handles the shell-depth distinction.

4. **A DEVIATION_LOG entry records this as a deliberate divergence**
   from OrcaSlicer. The divergence is opt-in: default config matches OrcaSlicer
   (gyroid sparse-only); the user must explicitly configure multi-role to
   activate it.

## Addendum — 2026-11-30 (wayfinder ticket 127)

Decision item 3 was wrong on one fact and incomplete on another. The emission
block was reachable but not "already correct for the multi-role case":
`emit_polys` passed one `sparse_infill_density` to every role, so an opted-in
gyroid top surface at the default 20% sparse density was a porous surface, and
the bridge density/flow keys were inert on the gyroid holder. Ticket 127's
ruling keeps the capability and fixes the roles:

- exposed top/bottom shells and internal solid emit at 100% — canonical
  `group_fills` (`Fill.cpp`) fixes `stInternalSolid` at `100.f` and defaults
  both surface densities to 100%. Draft packet
  `orca-feature-gaps_14_top-bottom-surface-keys` replaces the 100% constant
  with `top_surface_density` / `bottom_surface_density` when those keys land;
- bridges read `bridge_density` / `internal_bridge_density`,
  `bridge_flow` / `internal_bridge_flow` and `thick_bridges` /
  `thick_internal_bridges`, split on `internal_bridge_areas()` exactly as
  `rectilinear-infill` does;
- each role resolves its own declared line width through `resolve_role_width`,
  which makes the four previously inert width declarations live.

The divergence this ADR records remains the **pattern choice**, not the
density: gyroid fills a solid surface with a wave rather than a scan line, and
that stays opt-in. The default holders are unchanged.

## Consequences

**Positive**:
- Users gain an opt-in "gyroid-for-solid-shells" option. Some aesthetic and
  mechanical use cases (organic prints, flexible filaments) benefit from gyroid
  solid shells over monotonic lines.
- The dormant emission code becomes live and tested, rather than dead and
  untested. The existing `emit_polys` block gains real test coverage.
- Default behavior is unchanged — no existing print regresses. The divergence
  is purely additive (new claims on the manifest; no removal).

**Negative**:
- Diverges from OrcaSlicer parity. A user comparing PnP gyroid output to
  OrcaSlicer gyroid output under the same density/angle will see different
  solid-shell geometry if multi-role is configured. Documented in
  the deviation record so the divergence is not mistaken for a bug.
- Gyroid solid shells are filled at the role's canonical density (100% by
  default since ticket 127), but the wave pattern still leaves a wavy surface
  rather than a smooth scan line. For top/bottom surfaces where optical finish
  matters, this produces a textured surface instead of a smooth one. The user
  is responsible for knowing this when they opt in.
- The module now holds four claims, so the dispatcher's per-region claim
  resolution can route any of the four roles to it. The
  `docs/04_host_scheduler.md` rule that "a single module may hold multiple
  fill-role claims" already permits this; no scheduler change is needed.

**Trade-offs we explicitly accept**:
- Gyroid solid shells are geometrically valid but surface-finish-suboptimal.
  This is the user's choice, not the slicer's default. The slicer's job is to
  produce the geometry the user asked for, not to refuse a valid configuration.
- The divergence is opt-in only. Default config matches OrcaSlicer. We do not
  ship gyroid-for-solid-shells as the default.

## Future-Reviewer Notes

- **Do not remove the top/bottom/bridge emission from gyroid-infill "to match
  OrcaSlicer."** It is a deliberate opt-in user option (ADR-0027).
  Removing it closes the option. If OrcaSlicer adds a similar option later, the
  divergence closes naturally; until then, PnP offers it.
- **Do not change the default fill-holder config** to point solid roles at
  gyroid. The default stays rectilinear for solid shells.
- **The `solid_fill_role` mapping is shared** between rectilinear and gyroid
  (both have a copy). If it diverges, the divergence is a separate concern from
  this ADR.

## References

- `docs/adr/0025-infill-linker-as-raw-emit-post-pass.md` — Architecture A (modules emit raw; the gyroid rewrite follows this).
- `docs/DEVIATION_LOG.md` — this deliberate divergence.
- `modules/core-modules/gyroid-infill/gyroid-infill.toml` — the four fill claims.
- `modules/core-modules/gyroid-infill/src/lib.rs` — the multi-role emission and its per-role densities/widths.
- `crates/slicer-sdk/src/views.rs` — `should_emit` held-claim gate.
- `crates/slicer-ir/src/resolved_config.rs` — default fill-holder config.
- `crates/slicer-ir/tests/fill_holder_cli_binding_tdd.rs` — fill-holder CLI binding tests.
- OrcaSlicer `src/libslic3r/Fill/Fill.cpp` — OrcaSlicer's sparse-only gyroid + separate solid pattern selection.
- `docs/04_host_scheduler.md` — "a single module may hold multiple fill-role claims."

## Addendum — fifth claim, internal solid has its own holder

Gyroid declares `claim:internal-solid-fill` in addition to its four original
claims (ADR-0076 addendum). Its deep top shells and converted-island bucket are
gated on that claim and therefore follow `internal_solid_fill_holder`, not
`top_fill_holder` / `bottom_fill_holder`. Opt-in users who previously set
`top_fill_holder = "gyroid-infill"` to obtain gyroid deep top shells now set
`internal_solid_fill_holder = "gyroid-infill"`. The default holder remains
`rectilinear-infill`.
