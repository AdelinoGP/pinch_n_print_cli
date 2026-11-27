# 169 — Retire the invented 300 mm/s max on the host-owned wall speeds

Type: bug
Status: resolved
Assignee: wayfinder session (ses_de1137080ffeml4Y65YZ9cpqTk) — claimed 2026-11-27, resolved 2026-11-27
Blocked by: —
Map: ../map.md

## Question

Found while verifying [164](./164-align-typed-wall-speed-defaults-and-decouple-the-speed-doc-lock.md).

`classic-perimeters.toml` declares `max = 300.0` on `outer_wall_speed` and
`inner_wall_speed`. Both keys are host-owned (`ResolvedConfig` typed fields,
`denied_scopes` in the manifest) and the host bound table is `SPEED_BOUNDS`
(`crates/slicer-ir/src/feedrate.rs`), which declares `(0.0, None)` — no max —
for both. The module manifest's max still reaches the bounds index, so a value
canonical accepts is rejected:

```
$ pnp_cli slice ... --config '{"outer_wall_speed": 400.0}'
error: config resolution failed: config key 'outer_wall_speed': value 400 outside allowed range [0, 300]
```

Canonical declares both as `coFloats`, `min = 1`, no `max` (`PrintConfig.cpp`
`init_fff_params`). Ticket 113's ruling is that a maximum on a speed has no
canonical counterpart: it retired twelve invented maxima, and ticket 133
carried three more on module-owned speeds. These two rows survived because the
keys are host-owned rather than module-owned, which was outside 133's scope.

`overhang-classifier-default.toml` declares the same two keys without a max,
so `classic-perimeters` is the outlier.

## Resolve

Remove the invented `max = 300.0` from both rows, or record a deliberate
divergence with a measured reason. The map's standing ruling favours removing
an invented bound: canonical's `min`/`max` are GUI hints that
`ConfigBase::set_deserialize` never enforces, and this port's bounds are its
own divergence.

If removing: prove that `outer_wall_speed = 400` resolves and emits `F24000`
through the real slice path, that the `0.0` volumetric AUTO sentinel on these
keys still works (ADR-0072), and that no module-side read reintroduces the
bound. Do not touch `SPEED_BOUNDS` — it already has no max for these keys.

## Resolved when

The bound is either gone (with the two-run evidence above) or recorded as an
intended divergence, and `docs/15_config_keys_reference.md` still regenerates
cleanly.

## Answer

**Resolved 2026-11-27 — decided and implemented directly, no packet** (re-sized
at claim time under the *Packets are for complex implementation only* rule:
three manifest rows, one test inverted, one test added — no new geometry, IR,
WIT field, module, or claim seam).

### 1. Scope: three rows, not two

Deriving the two named rows from the tree found the same row a **third** time in
the same file: `gap_infill_speed`. It is host-owned by the same mechanism — a
`SPEED_KEYS` member with the same `(0.0, None)` `SPEED_BOUNDS` row
(`crates/slicer-ir/src/feedrate.rs`) and the same `denied_scopes` list for every
sub-print scope — and canonical declares it in the same shape:
`PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) has all three as
`coFloats`, `min = 1`, `nullable`, **no `max`**, defaults 60 / 30 / 60. (Unlike
the two wall speeds it is a `FeedrateConfig` field only, not a `ResolvedConfig`
typed field; that difference does not reach the bound.) Leaving it would have
re-filed this ticket for the same file. All three `max = 300.0` rows are removed
from `modules/core-modules/classic-perimeters/classic-perimeters.toml`;
`SPEED_BOUNDS` is untouched, as the ticket requires.

**This was a merge-residue regression, not an original row.** Ticket 113
retired these three rows in `f16c9ca5` (blob check: 0 occurrences of
`max = 300.0`). The 2026-10-19 `origin/master` merge into `orca-feature-gaps`
(`c70e1c0a`) reintroduced them (3 occurrences), and no later commit removed
them. Worse, the live-manifest test asserted the regression as desired
behaviour: `live_wall_speed_schema_admits_auto_zero_and_retains_numeric_bounds`
(`crates/slicer-config/tests/resolver_validation_tdd.rs`) read `max` out of the
TOML and asserted `301.0` rejects — green precisely while the defect was live,
because it tested the manifest copy rather than the host bound authority.

### 2. Real-flow evidence (before/after)

Command (module tree loaded explicitly, as ticket 164 measured):

```
pnp_cli slice --model resources/20mm_cube.obj \
  --module-dir modules/core-modules --no-default-module-paths \
  --config <json> --output <gcode> --no-progress-events
```

- **Before**, `{"outer_wall_speed": 400.0}`: exit 1,
  `config key 'outer_wall_speed': value 400 outside allowed range [0, 300]`.
- **After**, same config: `status: ok`. **500 outer-wall moves at `F24000`**
  (400 mm/s × 60), CONFIG_BLOCK `outer_wall_speed = 400`; inner walls stay 60
  (`F3600`, 500 moves) and the default roles are unchanged.
- **Default path** (no config): `cmp` **byte-identical** before/after.
- **AUTO sentinel** (`{"outer_wall_speed": 0.0, "inner_wall_speed": 0.0,
  "filament_max_volumetric_speed": 10.0}`): slices before and after to
  **byte-identical** G-code, with 1000 wall moves at `F6666` — the emitter-owned
  automatic branch still runs (not `F0`), CONFIG_BLOCK discloses `0`.
- **Third row**: `{"gap_infill_speed": 400.0}` slices, CONFIG_BLOCK discloses
  `gap_infill_speed = 400` (this model has no gap-fill moves, so there is no F
  to diff; acceptance is the change).
- **Floor intact**: a negative value still rejects at resolution
  (`assert_out_of_range`, new test below); no module-side read reintroduces the
  bound (the manifest is the only declarer of these keys' bounds beyond the
  host seed).

### 3. Tests

- **New** `host_owned_wall_and_gap_speeds_accept_values_above_the_retired_300_cap`
  (`crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`)
  — loads the **real** `classic-perimeters` manifest, resolves `400.0` for all
  three keys where it used to be `OutOfRange`, keeps `0.0` resolving (ADR-0072
  AUTO), and still rejects `-1.0`.
- **Inverted** `live_wall_speed_schema_admits_auto_zero_and_has_no_upper_bound`
  (formerly `..._retains_numeric_bounds`,
  `crates/slicer-config/tests/resolver_validation_tdd.rs`) — now asserts the
  live manifest declares **no** `max` for the three keys, seeds `max: None`, and
  accepts `400.0` alongside `0.0` / `30.0`; a negative still errors.

### 4. Check edits (named, per the hold-checks-fixed rule)

1. `live_wall_speed_schema_admits_auto_zero_and_retains_numeric_bounds` →
   `live_wall_speed_schema_admits_auto_zero_and_has_no_upper_bound`
   (`crates/slicer-config/tests/resolver_validation_tdd.rs`) — the check
   asserted the removed `max` and the rejected 301, so it moved **with** the
   change; it still pins the manifest min and the negative floor.
2. The new scheduler test is additive; no existing check was weakened or
   deleted.

### 5. Verification (all green)

`cargo test -p slicer-config --test resolver_validation_tdd` 7 ·
`cargo test -p slicer-scheduler --test scheduler_integration
config_bounds_enforcement` 34 (new case included) · `cargo test -p
classic-perimeters` 34 across 6 binaries · `cargo clippy -p slicer-config -p
slicer-scheduler --all-targets -- -D warnings` clean · `cargo xtask
gen-config-docs --check` OK (310 module keys, 68 host keys, 27 Orca deviations
— unchanged) · `cargo xtask check-deviations --check` OK · `cargo xtask
check-literals` 0 · `cargo xtask check-fmt` 62 clean · `cargo xtask
check-test-quality --report` 0 findings · `cargo xtask build-guests --check`
exit 0 after rebuilding **one** guest.

`classic-perimeters-guest` was correctly stale by fingerprint: every
depth-1 `*.toml` in a core module is a guest input (it drives
`ConfigView::from_declared`), so the manifest edit invalidates the artifact.
Rebuilt with `cargo xtask build-guests`, then re-ran the `outer_wall_speed =
400` slice: still `F24000`, byte-identical to the pre-rebuild run.

### 6. Doc and ledger impact

`docs/15_config_keys_reference.md` regenerated: the three rows move from
`[0.0, 300.0]` to `>= 0.0`; nothing else changes. No key added or removed, so
the queue count is unchanged. No deviation row: canonical declares no speed
maximum, and the port already records bounds enforcement itself as the
divergence.
