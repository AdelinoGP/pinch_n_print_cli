# 133 — Retire the invented `max = 300.0` on the three module-owned speed keys

Type: task
Status: resolved
Assignee: wayfinder session (ses_de5147ecbffeDa4e4eGyPGBctB) — claimed 2026-11-26
Blocked by: 155 (re-ground against ADR-0072 feedrate resolution and post-merge manifests)
Map: ../map.md

## Question

Filed by ticket 113, which found `max = 300.0` on twelve module-manifest rows
covering `FeedrateConfig`'s `SPEED_KEYS` and retired them: canonical declares
**no maximum on any speed key**, so the cap was a PnP invention that would
reject legitimate high-speed profiles.

Three rows with the identical cap were **deliberately left alone**, because they
are module-owned speeds outside `FeedrateConfig` and ticket 113 derived no
canonical bound for them. Changing them on the strength of a neighbouring key's
finding is the mistake the map's ticket-27 note warns about — re-derive the key,
do not generalise from its neighbour.

| key | manifest |
|---|---|
| `internal_solid_infill_speed` | `modules/core-modules/rectilinear-infill/rectilinear-infill.toml` |
| `support_ironing_speed` | `modules/core-modules/support-surface-ironing/support-surface-ironing.toml` |
| `wave_overhang_print_speed` | `modules/core-modules/wave-overhangs/wave-overhangs.toml` |

Decide and execute:

1. **Per key, derive the canonical declaration** from `PrintConfigDef`
   (`PrintConfig.cpp`) — min, max, type, default. `internal_solid_infill_speed`
   is a canonical key; `support_ironing_speed` and `wave_overhang_print_speed`
   may be PnP-specific, in which case say so and choose the bound deliberately
   rather than inheriting 300 by inertia. Cite by file + function, never line
   numbers; the oracle is the ticket-33 checkout.
2. **Whether any of them should join `SPEED_KEYS`** rather than stay
   module-owned. Ticket 109 already asks this for `support_ironing_speed`;
   re-derive its status at point of use rather than trusting this line. A key
   that joins inherits `SPEED_BOUNDS` and its const assertion automatically.
3. **`support_surface_ironing`'s schema test** asserts the literal `max = 300.0`
   (`modules/core-modules/support-surface-ironing/tests/support_ironing_config_schema_tdd.rs`)
   — update it with the manifest, do not weaken it to a range.

Read ticket 113's answer first for the canonical grounding and the
enforcement-is-a-divergence framing; do not re-derive them.

Not a queue key; changes no queue count.

### Premise update (applied by ticket 156, 2026-11-26; source: [155 asset § B3](./155-asset-layer-prep-and-feedrate-regrounding.md))

Premise stands unchanged (all three invented `max = 300.0` rows live;
`internal_solid_infill_speed` / `support_ironing_speed` / `wave_overhang_print_speed`
are all outside `SPEED_KEYS`). Three ADR-0072 constraints join the decision list:

1. `internal_solid_infill_speed` has **no** `FeedrateConfig` field to join —
   joining `SPEED_KEYS` is a behaviour change (new field + `SPEED_KEYS` /
   `SPEED_META` / `SPEED_BOUNDS` rows + a new `role_base_speed_mm_per_s` arm,
   `crates/slicer-gcode/src/emit.rs`), not a bounds edit.
2. Do not grant the `0.0` AUTO floor casually: it is per-key (exactly
   `outer_wall_speed` / `inner_wall_speed` / `gap_infill_speed` today, commit
   `70f00731`) and without an automatic-branch consumer a `0.0` base emits `F0`.
3. Removing the `max` is the parity action (canonical `PrintConfig.cpp`
   `init_fff_params` declares no speed maxima); keeping one is a deliberate,
   recorded divergence.

## Answer

**Resolved 2026-11-27 — decided and implemented directly, no packet** (re-sized
at claim time per the *Packets are for complex implementation only* rule: three
manifest bounds edits plus one feedrate-table join — no new geometry, IR, WIT
field, module, or claim seam).

### 1. Canonical declaration per key

Derived from `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) in the
ticket-33 oracle checkout (path re-derived at point of use), plus a whole-
`libslic3r/` name sweep for the two keys absent from `init_fff_params`:

| key | canonical | decision |
| --- | --- | --- |
| `internal_solid_infill_speed` | `coFloats`, nullable, `min = 1`, **no `max`**, default `ConfigOptionFloatsNullable{100}`; read by the fill/G-code speed path ("This is the speed for internal solid infill, not including the top or bottom surface") | canonical key; max retired (parity), min 1 kept, default adopted |
| `support_ironing_speed` | **no canonical counterpart** — `init_fff_params` declares `support_ironing`, `support_ironing_pattern`, `support_ironing_flow`, `support_ironing_spacing` and one global `ironing_speed`, never a support-ironing speed (ticket 109's finding, re-derived) | PnP-only; max retired deliberately (family rule below), `min = 1.0` kept |
| `wave_overhang_print_speed` | **no canonical counterpart** — no `wave_overhang*` key exists anywhere in `libslic3r/` | PnP-only; max retired deliberately, `min = 0.1` kept |

Canonical declares **no maximum on any speed key**, and this port's bounds are
enforced where canonical's are GUI-hint only (ticket 113's framing): removing
each `max = 300.0` is the parity action (ADR-0072 constraint 3), and for the
two PnP-only keys the same family rule applies — ticket 113 set the PnP-only
speed family (`thin_wall_speed`, `bottom_surface_speed`, `prime_tower_speed`)
at `min 1.0` with **no max**, and the downstream factor clamp
(`feedrate_from_base_mm_per_s`'s `(0.05, 5.0)` clamp) already bounds the effect
of any large value, so the cap rejected profiles the pipeline handles safely.
The kept mins are deliberate and unchanged: `wave_overhang_print_speed`'s `0.1`
admits its slow-ratio regime (it is a ratio input, see below), the other two sit
in ticket 113's `min = 1.0` family. **No `0.0` AUTO floor is granted to any of
the three** (ADR-0072 constraint 2: none has an automatic-branch consumer).

### 2. `SPEED_KEYS` membership (ADR-0072 constraint 1; 155 asset § B6 item 5)

- **`internal_solid_infill_speed` joins `SPEED_KEYS` — executed.** § B6 item 5
  is directive ("must add the field **and** retarget the arm, or the key stays
  inert"): the key was read by `RectilinearInfill::from_config`
  (`modules/core-modules/rectilinear-infill/src/lib.rs`) into a field nothing
  consumed, while `role_base_speed_mm_per_s` (`crates/slicer-gcode/src/emit.rs`)
  aliased `InternalSolidInfill` to `sparse_infill_speed`. The join adds
  `FeedrateConfig::internal_solid_infill_speed` (`crates/slicer-ir/src/feedrate.rs`)
  with canonical's **100.0** default — equal to `sparse_infill_speed`'s default,
  which is what the alias resolved, so the default path is byte-identical — plus
  the `SPEED_KEYS` / `SPEED_META` / `SPEED_BOUNDS` rows (`(1.0, None)`,
  positional, const-asserted), the retargeted arm, the `docs/config/host-keys.toml`
  `[speeds]` row, and the compile-forced destructure in
  `speeds_match_feedrate_default`
  (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`).
- **`support_ironing_speed` stays module-owned.** Ticket 109's ruling re-derived
  at point of use and standing: it is a module-local normalization input that
  produces the path `speed_factor`; joining `SPEED_KEYS` would create a second
  feedrate mechanism for the `Ironing` role (whose base is the host
  `ironing_speed`) and add a host field with no canonical counterpart. Its
  schema test pins the non-membership.
- **`wave_overhang_print_speed` stays module-owned.** It is a PnP-only ratio
  input (`speed_factor = wave_overhang_print_speed / bridge_speed`, self-
  cancelling against the `BridgeInfill` base and fail-closed via
  `ERR_SPEED_FACTOR` — 155 asset § B4 correction 4 pins this pattern as
  legitimate), not a role base, so it has no arm to retarget.

The `rectilinear-infill.toml` row's default moved **60.0 → 100.0** and gained
`denied_scopes` matching `SPEED_DENIED_SCOPES` and its `sparse_infill_speed` /
`top_surface_speed` sibling rows: the key is now host-declared, so the manifest
default is documentation, and 60.0 documented a value nothing shipped (see the
measurement below). This **closes one generated deviation row** (tree 60.0 vs
Orca 100.0): `docs/15_config_keys_reference.md` now generates 29 deviations
(was 30), re-derived by `cargo xtask gen-config-docs`.

### 3. Behaviour change at non-default values — measured on the real flow

Pre/post comparison used a pre-change `pnp_cli` built from a path-limited
`git stash` of this ticket's 13 files (stash entry **kept**, per the keep-stashes
rule), slicing `resources/cube_4color.3mf` through
`--module-dir modules/core-modules --no-default-module-paths`:

- **`{"internal_solid_infill_speed": 200, "sparse_infill_speed": 120}`**: the
  928 internal-solid moves flip **`F7200` → `F12000`** (120 mm/s alias → 200
  mm/s own key; same move count, pure F change) while sparse stays `F7200`.
  Post-change G-code keeps the two roles on separate keys in the same file.
- **`{"internal_solid_infill_speed": 350}`** slices `status: ok` where the old
  `max = 300.0` rejected the value as `OutOfRange` at config resolution.
- **Default path (no config)**: `resources/20mm_cube.obj` pre vs post G-code
  differ by **exactly one line** — the CONFIG_BLOCK disclosure
  `; internal_solid_infill_speed = 60` → `= 100`; every motion line is
  byte-identical. The pre value was a misdisclosure: the block advertised 60
  (the manifest default) while the emitter ran the role at the sparse alias,
  100. Post-change the disclosure equals both canonical's default and the live
  base.

### 4. Tests

- `internal_solid_infill_speed_drives_the_internal_solid_role`
  (`crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs`) — `F12000` vs
  `F7200` at non-default values; default-path identity of the two roles' F.
- `module_owned_speeds_accept_values_above_the_retired_300_cap`
  (`crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`)
  — 320 mm/s resolves through the **real** manifests of all three modules where
  it used to be `OutOfRange`; each kept min still rejects below its floor. The
  fixture pairs each subject with `classic-perimeters` because
  `ConfigBoundsIndex::from_modules` fails closed when a `base_key =
  "nozzle_diameter"` row has no declarer in the loaded set.
- `support_ironing_is_the_only_gate_and_sibling_schema_is_unchanged`
  (`modules/core-modules/support-surface-ironing/tests/support_ironing_config_schema_tdd.rs`)
  — the expected-literal pin updated **with** the manifest (ticket step 3: not
  weakened to a range).
- `no_speed_key_carries_an_upper_bound` / `every_speed_key_is_bounds_checked`
  (`config_bounds_enforcement_tdd.rs`) now cover the joined key automatically
  through `slicer_ir::feedrate::speed_bounds()`.

### 5. Verification (all green)

`slicer-ir --lib` 50 · `slicer-config scope_eligibility_tdd` 8 ·
`slicer-gcode gcode_feedrate_emission_tdd` 18 · `slicer-runtime unit
host_keys_doc_lock` 4 · `slicer-scheduler scheduler_integration
config_bounds_enforcement` 33 · `support-surface-ironing` 20 · `wave-overhangs`
17 · `rectilinear-infill` 39 · `slicer-runtime executor`
`lightning_pipeline_linked` 1 + `source_identity_repair` 4 · `slicer-runtime
--test e2e` **177/177** · `slicer-runtime --test contract` **315/315** ·
60 guests rebuilt via `cargo xtask build-guests` (after `--check` reported
stale) · `cargo xtask gen-config-docs --check` OK · `check-literals` 0 ·
`check-test-quality --report` 0 findings · `check-fmt` 62 clean ·
`cargo clippy --workspace --all-targets -- -D warnings` clean. The e2e bucket's
first run was red ×55 on one root cause — `pnp_cli.exe` absent because an
earlier build was interrupted mid-compile (the harness itself named it: "run
`cargo build -p pnp-cli`"); rebuilt and re-ran **177/177 green**, so no
failure survived contact with a present binary.

### 6. Check edits (named, per the hold-checks-fixed rule)

All four are checks on the surface this ticket changes (the speed-key table and
its bounds) and moved **with** the change:

1. `speed_denial_table_is_positionally_aligned_with_speed_keys`
   (`crates/slicer-ir/src/resolved_config.rs`) — frozen count `26` → `27`, and
   the message stops quoting "AC-1 names 26 speed keys" as a frozen roster
   (ledger-fact rule).
2. `assert_host_denial_roster_is_exact` + two comment texts
   (`crates/slicer-config/tests/scope_eligibility_tdd.rs`) — same count move.
3. The expected TOML literal in
   `support_ironing_is_the_only_gate_and_sibling_schema_is_unchanged` — `max =
   300.0` removed from the pinned row (update-with-the-manifest, per step 3).
4. `speeds_match_feedrate_default`
   (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`) — destructure
   and the `26`-sized array extended to `27`; this is the check's own
   compile-forced bidirectionality mechanism (a new `FeedrateConfig` field
   cannot compile the target until listed).

### 7. Records

- **No `DEVIATION_LOG.md` rows added**: all three bound removals and the
  default alignment move toward canonical, and the generated deviation table
  shrinks by one (29, re-derived at write time).
- The scalar shape of `internal_solid_infill_speed` where canonical declares
  `coFloats` is the standing scalar-global class (ticket 04's ruling;
  `coerce_scalar_list` keeps element 0 at ingest; per-tool vector ingest rides
  ticket 125). Pre-existing shape, unchanged here.
- Not a queue key; queue count unchanged. No map fog graduated and no ticket
  invalidated beyond the map Notes clause "until 133", which this resolution
  discharges.
