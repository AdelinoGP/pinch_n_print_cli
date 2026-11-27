# 164 — Align the two typed wall-speed defaults to canonical 60, and make the speed doc lock read the lived value

Type: task
Status: resolved
Assignee: wayfinder session (ses_de1388731ffemlpkUiUmOFFTWR) — claimed 2026-11-27, resolved 2026-11-27
Blocked by: 155 (resolved 2026-11-26); 134 resolved 2026-11-27 — its measured Answer records default F3000 and explicit 30/45 → F1800/F2700; the ordering clause in step 4 is discharged
Map: ../map.md

## Question

**`outer_wall_speed` and `inner_wall_speed` are documented, defaulted and
canonical-bound at 60 mm/s — but the pipeline actually runs them at 50, and
nothing in the tree notices.**

Filed by [ticket 155](./155-reground-layer-preparation-and-feedrate-on-map-and-open-tickets.md).
Measured at `9efb3050`:

- `ResolvedConfig` declares `cli "outer_wall_speed" outer_wall_speed: f32 = 50.0`
  and `cli "inner_wall_speed" inner_wall_speed: f32 = 50.0`
  (`crates/slicer-ir/src/resolved_config.rs`).
- `FeedrateConfig::default()` declares **60.0** for both
  (`crates/slicer-ir/src/feedrate.rs`), and `docs/config/host-keys.toml` `[speeds]`
  documents 60.0 for both.
- Canonical `PrintConfig.cpp` `init_fff_params` declares both as `coFloats`,
  `min = 1`, `nullable = true`, `set_default_value(new ConfigOptionFloatsNullable{60})`.
- `docs/DEVIATION_LOG.md` has **87** rows and none names either key.

The live path takes the **50.0**, not the 60.0: `overlay_expanded_global`
(`crates/slicer-runtime/src/run.rs`) inserts every `ResolvedConfig::to_config_map()`
pair over the module config source, and
`DefaultGCodeEmitter::new_with_config(..., FeedrateConfig::from_raw_config(&expanded_global_source))`
builds the emitter's table from that overlaid map. `seed_registry_defaults`
(`crates/slicer-config/src/resolution.rs`) does **not** rescue the registry value
for these two, because it skips any key whose canonical identity is a
`declare_resolved_config!` typed field — so the typed default shadows the
`FeedrateConfig` default, which in turn shadows the module manifests.

`speeds_match_feedrate_default`
(`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`) locks
`host-keys.toml` against `FeedrateConfig::default()`, so both sides read 60 and
the test is green while the slicer emits 50 mm/s walls. `gen_config_docs`'
deviation gate reads the same doc rows, so it is green too.

**This is the map's documented "a manifest `default =` is DEAD" hazard, moved one
level up: the doc lock compares the default nobody uses.** The other 23 `[speeds]`
rows are fine — every one is host-declared through `SPEED_KEYS`, so the registry
seeds exactly the `FeedrateConfig::default()` value that the doc row mirrors.
`sparse_infill_speed`, the third typed speed key, agrees on all three sites
(100.0) because ticket 114 already aligned it.

### Decide and execute

1. **Confirm the emitted value before changing anything.** Slice one fixture
   (a cube is enough) and grep the outer-wall `F` word. The 50-vs-60 finding above
   is a source-derived call chain, not a byte-level observation; the ticket's
   first act is to close that gap. Record the observed `F` and the `;TYPE:Outer
   wall` line it sits on.
2. **Decide: align or record.** Aligning to canonical 60 is the default under the
   map's standing parity policy (ticket 100's `prime_volume`/`enable_prime_tower`
   precedent, ticket 134's ruling). Recording it as a `DEV-###` row is the
   alternative only if a measured reason exists to keep 50 — "it changes
   baselines" is a cost, not a reason, and must not be used as one.
3. **Fix the detection, not just the value.** A green `speeds_match_feedrate_default`
   must not be possible while the lived default disagrees with the doc row.
   Either extend the lock to compare `ResolvedConfig`'s typed defaults for the
   two keys against their `[speeds]` rows (a second assertion in the same test is
   enough), or have `host-keys.toml`'s `[speeds]` header say which rows are
   shadows of a typed field and which are the live `FeedrateConfig` value. Do not
   weaken the existing assertion.
4. **Land in the right order relative to [ticket 134](./134-retire-classic-perimeters-speed-factor-bases.md).**
   At defaults `configured_speed_factor(50.0) = 50/50 = 1.0` coincides with the
   host base **only because both are 50**. Moving the default to 60 before
   `BASE_SPEED` is retired makes the same default emit `F = 60 × 60 × 1.2 = 4320`
   (72 mm/s, 20 % over). **Ticket 134 retires `BASE_SPEED` first, or the two land
   together.**
5. **Regenerate and re-baseline.** `cargo xtask gen-config-docs` after the change;
   any fixture whose wall `F` moves is a predicted-movement re-record, listed
   explicitly. Do not re-baseline a fixture this change does not touch.

Not a queue key. Changes no queue count.

### Premise update (2026-11-27, from ticket 134's resolution)

Step 4's ordering clause is discharged: ticket 134 retired `BASE_SPEED` and
classic-perimeter paths now carry the neutral factor. Measured on the 20 mm box:
the default slice emits `F3000` (50 mm/s) unchanged, and explicit
`outer_wall_speed = 30` / `inner_wall_speed = 45` emit exactly `F1800` /
`F2700`. Moving the typed default to 60 therefore changes the default path to
`F3600` with no multiply-through left to compensate. The manifest defaults
(30 / 45) remain dead declarations; align them here as step 2 planned.

## Answer

**Resolved 2026-11-27. Both wall speeds now default to canonical 60 mm/s at
every site, and the speed doc lock reads the value the pipeline actually uses.**

### Measured before / after

Debug `pnp_cli`, `resources/20mm_cube.obj`, default config:

- **Before:** all 500 outer-wall and all 500 inner-wall moves carried `F3000`
  (50 mm/s), and the CONFIG_BLOCK disclosed `; outer_wall_speed = 50` /
  `; inner_wall_speed = 50`.
- **After:** the same slice emits `F3600` (60 mm/s) on both wall types, and the
  CONFIG_BLOCK discloses `60`.
- **Explicit values still resolve exactly:** `outer_wall_speed = 30` emits
  `F1800`, `inner_wall_speed = 45` emits `F2700` (the ticket-134 measurement,
  re-confirmed here).

### Changes

1. `crates/slicer-ir/src/resolved_config.rs` — the two `cli` typed defaults
   moved 50.0 → 60.0. This is the lived default: `to_config_map()` overlays
   the module config source before `FeedrateConfig::from_raw_config` runs.
2. `modules/core-modules/classic-perimeters/classic-perimeters.toml` — the
   dead manifest declarations moved 30.0/45.0 → 60.0. They remain
   documentation-only (the host typed field wins) but no longer contradict the
   value in force. `overhang-classifier-default` already declared 60.
3. `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` — the lock now
   derives the lived default per row: when the key is in
   `ResolvedConfig::typed_field_keys()`, it asserts against
   `ResolvedConfig::default().to_config_map()`; otherwise against
   `FeedrateConfig::default()`. No hand-maintained typed-key roster, and a
   future typed speed field is covered automatically.
4. **Falsified the new lock:** flipping the typed defaults back to 50 makes
   `speeds_match_feedrate_default` fail with
   `[speeds.outer_wall_speed]: host-keys.toml=60 != lived default=50 (typed
   ResolvedConfig field: true)`. Restored 60. The old form passed at 50 — this
   is the defect class the ticket named.
5. `cargo xtask gen-config-docs` — doc 15's module table reads 60.0 for both
   rows, and the two deviation entries (`45.0 → 60.0`, `30.0 → 60.0`) are gone;
   the generated deviation table drops 29 → 27 rows. No `DEVIATION_LOG` row
   (the defaults now match canonical).
6. `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs` — the frozen
   3.0.0 fixture's `archived_default` now pins the two archived 50.0 wall
   speeds beside the already-pinned `sparse_infill_speed: 50.0`. Whole-struct
   equality is retained; the fixture still reproduces the archived default, not
   today's.
7. **Pre-existing red fixed (not caused by this ticket):**
   `per_layer_config_speed_override` asserted the pre-134 module division
   (`30/50 = 0.6`, `40/50 = 0.8`). It fails at HEAD — verified by
   `git stash` + re-run: `outer wall speed_factor should be 0.6, got 1`.
   Renamed to `per_layer_speed_overrides_do_not_reintroduce_module_scaling`
   and re-pinned at the neutral factor 1.0 that ticket 134 established; the
   per-layer propagation intent stays covered by
   `per_layer_config_wall_count_override`.
8. **Filed [169](./169-retire-invented-max-on-host-owned-wall-speeds.md)** for
   a leftover of the same class found while probing bounds:
   `classic-perimeters.toml` still declares `max = 300.0` on both host-owned
   wall speeds, so `outer_wall_speed = 400` fails with
   `value 400 outside allowed range [0, 300]` where canonical declares no max
   (`PrintConfig.cpp` `init_fff_params`; ticket 113's no-max rule).

### Verification

- Slice observations above (default, 30/45 override, 400 probe).
- `cargo test -p slicer-ir -p classic-perimeters --no-fail-fast` — 30 test
  binaries green.
- `cargo test -p slicer-gcode --no-fail-fast` — 19 binaries green.
- `cargo test -p slicer-runtime --no-fail-fast` — unit 151, integration 385
  (4 ignored), executor 242, e2e 177 (1 ignored), plus the smaller buckets
  green. The only red was the pre-existing stale contract test above; after the
  fix the contract bucket re-ran 315/315 green (production code unchanged
  between the two runs).
- `cargo xtask build-guests` rebuilt all 49 guests (slicer-ir is in every
  closure); `cargo xtask build-guests --check` exit 0 afterwards.
- Gates: `cargo build --workspace`; `cargo clippy --workspace --all-targets --
  -D warnings`; `cargo xtask check-fmt` (62 clean); `cargo xtask check-literals`
  (0); `cargo xtask check-test-quality --report` (0 findings);
  `cargo xtask check-deviations --check` (OK).
