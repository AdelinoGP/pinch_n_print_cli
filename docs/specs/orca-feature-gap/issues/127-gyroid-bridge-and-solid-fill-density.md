# 127 — Rule on gyroid-infill's density for solid, top/bottom and bridge surfaces

Type: grilling
Status: resolved
Assignee: wayfinder session (ses_dd174173dffev5u9ifcXY6o62R) — claimed & resolved 2026-11-30
Blocked by: —
Map: ../map.md

## Question

**`gyroid-infill` fills every role it holds at `sparse_infill_density`. Canonical
never does that for a solid surface. What should this port do — force the solid
density like canonical, honour the per-role density keys inside gyroid, or stop
gyroid holding the solid/bridge claims at all?**

Filed by ticket 34 (P27).

### What was measured

`GyroidInfill::run_infill` (`modules/core-modules/gyroid-infill/src/lib.rs`)
resolves **one** density — `resolve_percent_float(region, "sparse_infill_density",
…)` — and its `emit_polys` closure passes that same `region_density` to
`fill_expolygon` for all four roles it emits: `SparseInfill`, `TopSolidInfill`,
`BottomSolidInfill` and `BridgeInfill`. Its manifest holds
`claim:sparse-fill`, `claim:top-fill`, `claim:bottom-fill`, **and**
`claim:bridge-fill` (`modules/core-modules/gyroid-infill/gyroid-infill.toml`).

Canonical `Fill::make_fills` (`Fill.cpp`) does the opposite. For a solid surface
it overrides both pattern and density: an external non-bridge surface takes
`top_surface_pattern` / `bottom_surface_pattern` with
`top_surface_density` / `bottom_surface_density`; a solid infill surface takes
`internal_solid_infill_pattern` at `density = 100`; anything else solid —
**which is where a bridge lands** — is forced to `ipRectilinear` (or `ipMonotonic`
when `top_surface_pattern` is monotonic) at `density = 100`, then overridden again
by `bridge_density` / `internal_bridge_density`. Gyroid is never the pattern of a
bridge or a solid surface in canonical.

So on this port, selecting gyroid as the `claim:top-fill` / `claim:bottom-fill` /
`claim:bridge-fill` holder yields a **porous top surface and a hollow bridge** at
any `sparse_infill_density` below 100%, and P27's three keys
(`bridge_density`, `internal_bridge_density`, `thick_internal_bridges`) drive
nothing at all on that holder — they are live only on `rectilinear-infill` and
`wave-overhangs` (ticket 34).

### What this ticket must settle

1. Is a gyroid *solid* surface a deliberate divergence this port keeps (a
   capability canonical lacks), or a defect?
2. If it is kept, which density does each role read — the per-role keys
   (`top_surface_density`, `bottom_surface_density`, `bridge_density`,
   `internal_bridge_density`) or a forced 100%? Note the per-role keys belong to
   other packets in the queue, so the ruling scopes work outside this ticket.
3. Does `thick_internal_bridges` mean anything for a gyroid bridge (there is no
   line spacing to widen in the same sense), or is the answer that gyroid must
   not hold `claim:bridge-fill`?
4. If a claim is dropped from the manifest, check
   `validate_startup_dag_with_configured_holders`
   (`crates/slicer-scheduler/src/validation.rs`) — an unmatched holder is now a
   fatal error, so dropping a claim changes what configs are valid.

### Premise update (applied by ticket 156, 2026-11-26; source: [155 asset § B3](./155-asset-layer-prep-and-feedrate-regrounding.md) companion — sweep-verified)

Premise holds: `modules/core-modules/gyroid-infill/src/lib.rs` reads only
`sparse_infill_density` for density (module-global `from_config` + per-region
`resolve_percent_float`), plus `infill_direction` and six width keys
(`line_width`, `bridge_line_width`, `initial_layer_line_width`,
`sparse_infill_line_width`, `internal_solid_infill_line_width`,
`top_surface_line_width`). No bridge / top-surface / bottom-surface /
internal-solid density key is read or declared in `gyroid-infill.toml`
(`sparse_infill_speed` is declared but host-owned). The related fog patch
("Gyroid solid-fill density semantics") is unchanged and is this ticket's
subject alongside bridges.

## Answer

**Ruling (grilling, 2026-11-30): gyroid keeps all four fill claims, and every
role now carries canonical density and width. The divergence is the *pattern
choice*, not the density.**

### The questions settled

1. **Capability kept; ADR-0027 stands.** Returning gyroid to sparse-only would
   have dropped three claims and turned an existing
   `top_fill_holder = "gyroid-infill"` into a fatal
   `ClaimHolderDoesNotDeclareClaim` from
   `validate_startup_dag_with_configured_holders`
   (`crates/slicer-scheduler/src/validation.rs`). The accepted divergence is
   that gyroid may be the *pattern* for top/bottom/bridge; the defect was the
   density it reused.
2. **Density is per role.** Exposed top/bottom and internal solid emit at
   `SOLID_DENSITY = 1.0` (canonical `group_fills` (`Fill.cpp`) defaults both
   surface densities to 100% and fixes `stInternalSolid` at `100.f`). The two
   per-role keys (`top_surface_density` / `bottom_surface_density`) do not
   exist in this tree yet; draft packet
   `orca-feature-gaps_14_top-bottom-surface-keys` now owns declaring them on
   gyroid and reading them there, replacing the constant (its AC-N5 was
   amended from "gyroid declares neither" to the new split). Sparse keeps
   `sparse_infill_density` with its per-region override.
3. **Bridge role stays, with canonical density and flow.** External bridge
   polygons read `bridge_density` + `bridge_flow` + `thick_bridges`; internal
   bridge polygons read `internal_bridge_density` + `internal_bridge_flow` +
   `thick_internal_bridges`, split on `internal_bridge_areas()` exactly as
   `rectilinear-infill` does. The internal group emits
   `InternalBridgeInfill`. The thick arm reuses canonical
   `LayerRegion::bridging_flow` through `canonical_bridging_flow` /
   `bridging_flow` (`crates/slicer-core/src/flow.rs`), so the wave spacing base
   is the round-thread spacing and the emitter's flow factor carries the
   round-thread cross-section.
4. **Per-role widths are in scope.** Every emitted role resolves its width
   through `resolve_role_width`; `bridge_line_width`,
   `initial_layer_line_width`, `internal_solid_infill_line_width` and
   `top_surface_line_width` were declaration-only before and now change the
   emitted stroke width. `bridge_line_width` was the `Point3WithWidth.width`
   on every path, which is why the thick-bridge flow had nowhere to land.

The ticket's earlier "porous top at sparse density" description was confirmed
at claim time and is falsified by the new tests: the same solid polygons emit
byte-identical paths at `sparse_infill_density` 0% and 80%.

### Implemented

- `modules/core-modules/gyroid-infill/src/lib.rs` —
  `GyroidInfill::{from_config, run_infill, fill_expolygon}`: per-role density,
  spacing base, width and flow factor; the early `self.density <= 0` return
  removed (it suppressed solid roles at sparse density 0); per-region
  `line_width` / `bridge_line_width` / `bridge_density` /
  `internal_bridge_density` overrides.
- `modules/core-modules/gyroid-infill/gyroid-infill.toml` — the canonical
  bridge family (`bridge_density`, `bridge_flow`, `thick_bridges`,
  `internal_bridge_density`, `internal_bridge_flow`,
  `thick_internal_bridges`), mirroring `rectilinear-infill`'s declarations.
- `modules/core-modules/gyroid-infill/tests/gyroid_infill_tdd.rs` — seven new
  tests: `solid_roles_ignore_sparse_density`,
  `bridge_density_scales_waves_and_region_override_wins`,
  `internal_bridge_uses_internal_density_and_role`,
  `role_line_widths_are_live`, `first_layer_uses_initial_layer_line_width`,
  `thick_internal_bridge_uses_round_thread_flow`,
  `external_bridge_flow_is_read`.
- `modules/core-modules/gyroid-infill/src/property_tests.rs` — the
  feature-gated property module adapted to the separated spacing/width
  arguments (mutation controls and shrink probes still pass).
- `crates/slicer-runtime/tests/contract/integrated_parity_gyroid_infill_tdd.rs`
  — bound-view fixture seeds the six new keys.

### Verification (run 2026-11-30)

- `cargo test -p gyroid-infill` — 27 passed / 0 failed.
- `cargo test -p gyroid-infill --features property_testing` — the deterministic
  controls and shrink matrices pass; the two `proptest_*` entry points report
  the pre-existing registry-context requirement (`cargo xtask test
  --properties`) rather than a code failure.
- `cargo test -p slicer-runtime --test contract integrated_parity_gyroid_infill`
  — 1 passed (native/wasm parity, guest rebuilt).
- `cargo test -p slicer-runtime --test contract native_infill_claim_resolution`
  — 2 passed.
- `cargo test -p slicer-runtime --test integration multi_infill_holder_dispatch`
  — 6 passed; `--test integration infill_partitioned_input` — 7 passed.
- `cargo test -p slicer-runtime --test e2e slice_e2e_real_pipeline_produces_gcode`
  — 1 passed (default holders unchanged).
- `cargo test -p slicer-config` — all binaries green.
- `cargo clippy --workspace --all-targets -- -D warnings`, `cargo build
  --workspace`, `cargo xtask check-literals`, `cargo xtask check-fmt`,
  `cargo xtask check-test-quality --report` — clean.
- `cargo xtask build-guests --check` — exit 0 after rebuilding
  `gyroid-infill-guest`.
- Live slice: `pnp_cli slice --model resources/20mm_cube.obj --config
  target/gyroid-verify-config.json` with
  `top_fill_holder`/`bottom_fill_holder`/`bridge_fill_holder = "gyroid-infill"`,
  `top_surface_line_width = 0.6`, `bridge_density = 50%` completes; the footer
  CONFIG_BLOCK carries those effective values and the emitted roles include
  `Top surface`, `Internal solid infill` and `Internal Bridge`; no non-finite
  coordinates. The default-holder slice is byte-comparable size and shape
  (47 KB vs the gyroid holder's denser 1.1 MB at 6 fully-solid layers).

### Records

- `DEV-115` (`docs/DEVIATION_LOG.md`) updated: the divergence is the pattern;
  density/width are now canonical per role.
- [ADR-0027](../../adr/0027-gyroid-multi-role-fill-holder.md) gains a
  2026-11-30 addendum correcting Decision item 3 ("the existing block is
  already correct") and the stale "solid shells are not 100% dense"
  consequence.
- Draft packet `orca-feature-gaps_14_top-bottom-surface-keys` amended in
  place: AC-4, AC-N5, the in-scope density items, the out-of-scope bullet,
  the in-tree grounding note, the design's file boundary, Steps 9–11 and the
  guest count.
- `docs/15_config_keys_reference.md` regenerated; the regenerated diff also
  drops the stale `overhang_reverse_threshold` row that ticket 185's removal
  had left behind.

### Residuals (recorded, not hidden)

- `top_surface_density` / `bottom_surface_density` are not declared on gyroid
  yet; exposed shells are 100% until packet 14 lands. That handoff is now
  inside packet 14's contract, not a separate fog patch.
- The gyroid bridge's *rotation* still follows `infill_direction` (the
  pattern's own angle); `rectilinear-infill` uses the detected
  `bridge_orientation_deg`. This ticket ruled density and width, not bridge
  angle; the divergence lives inside DEV-115's pattern clause.
- Nothing else in this subject remains unspecified; the map's fog patch
  "Gyroid solid-fill density semantics" is retired by this ruling.
