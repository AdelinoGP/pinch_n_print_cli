# 184 — Typed config resolution rejects real/canonical wire spellings (`fan_max_speed` 3MF metadata; `filament_cost` numeric lists)

Type: task
Status: resolved
Assignee: wayfinder session (ses_dd5340f4effeb7s5SLoJzK9RF7) — claimed 2026-11-30, resolved 2026-11-30
Blocked by: —
Map: ../map.md

## Question

Two measured rejections where typed config resolution refuses a spelling the
real Orca wire (or canonical's own type) uses. Both fail the **whole slice**,
loudly, before any emission. Surfaced 2026-11-30 by
[179](./179-implement-filament-cost-statistics.md)'s verification (Authoring
Rule 9 — facts re-derived at filing time).

### Item 1 — `pnp_cli slice` cannot slice any real Orca-exported 3MF (severe)

Repro (current tree, `resources/cube_4color.3mf`, no `--config` at all):

```
$ ./target/debug/pnp_cli.exe slice --model resources/cube_4color.3mf \
    --module-dir modules/core-modules --output out.gcode
Warning: <config-ingestion>: UntypedValue { key: "wipe_tower_y", declared_type: "float", authored: "[String(\"134.029\")]" }
Warning: <config-ingestion>: UntypedValue { key: "z_hop", declared_type: "float", authored: "[String(\"0.4\")]" }
error: config resolution failed: config key 'fan_max_speed': expected Percent value, got String
```

Identical with and without `--no-default-module-paths`, with and without
`--config`. Facts re-derived at filing: `cargo xtask build-guests --check`
exits `0` (not guest staleness); the failure is at config resolution of a key
this ticket's filing diff never touches (ticket 140's structural-attribution
precedent); the model-metadata seeding path
(`opts.config_overrides`, `crates/slicer-runtime/src/run.rs`) carries Orca's
`project_settings.config` wire, where scalar keys arrive as one-element string
lists (`wipe_tower_y`, `z_hop` warn `UntypedValue`) and `fan_max_speed` arrives
in a spelling the strict extractor rejects with `TypeMismatch` ("expected
Percent value, got String" — the `Display` at
`crates/slicer-ir/src/resolved_config.rs`, raised through the scheduler's
per-type extractor in `crates/slicer-scheduler/src/config_resolution.rs`, whose
`"percent"` arm labels its expectation "Percent"). Meanwhile
`ConfigIngestor::coerce_value`'s `"percent"` arm
(`crates/slicer-config/src/ingestion.rs`) accepts `ConfigValue::String` via
`parse_percent` — so the coercion chain that would normalise the spelling is
not reaching (or not covering) this value shape. Any Orca-exported 3MF carries
`fan_max_speed` in `project_settings.config`, so the CLI model-metadata path
is broken for real-world files; the runtime e2e suite slices the same fixture
through the same CLI (`slicer_cache::cached_run`,
`crates/slicer-runtime/tests/common/slicer_cache.rs`) and asserts success
(`painted_cube_3mf_reaches_paint_segmentation`,
`crates/slicer-runtime/tests/e2e/cube_painted_e2e_tdd.rs`) — re-run that binary
at claim time and reconcile: either the test is currently red, or an
environmental delta hides the defect from it.

### Item 2 — `filament_cost` numeric lists rejected (`coFloats` is numeric in canonical)

`{"filament_cost": [25]}` (or any non-string elements) in `--config` fails
with `error: config resolution failed: config key 'filament_cost': expected
String value, got Int` (warning first:
`UntypedValue { key: "filament_cost", declared_type: "string-list", authored:
"[Int(0)]" }`). Canonical declares `filament_cost` as `coFloats`
(`PrintConfigDef::init_fff_params`, `PrintConfig.cpp`), so numeric lists are
canonical spelling; the port's `HOST_RUNTIME_KEYS` row declares it
`string-list` (`crates/slicer-ir/src/resolved_config.rs`), which matches the
Orca 3MF wire (string arrays, `["25"]` — the spelling
`crates/slicer-config/tests/resolved_config_view_tdd.rs` authors and the one
that works). Ticket 179 recorded the choice (row untouched) and shipped on the
string wire. Decide: retype the row (`printable_area`'s `"float-list"` row is
the in-tree precedent — note its ingestion arm also flattens bed-point strings,
so the element-shape contract must be re-read first), or extend the
`string-list` coercion to parse numeric elements, or rule the numeric spelling
unsupported and make the error name the accepted spelling. The sibling rows
`filament_colour` / `extruder_colour` (genuinely strings) must not lose
strictness.

### What to do

Root-cause the coercion/extraction chain (ingest →
`ConfigIngestor::coerce_value` / `coerce_scalar_list` → registry resolution)
against both items before editing (map Workflow: verify the root cause, no
band-aids), fix under ADR 0067–0070's config-scope rules, and pin both
spellings with tests (`crates/slicer-config/tests/ingestion` +
`typed_scope_ingestion_tdd.rs` families; a real-3MF CLI e2e for item 1).
Item 1 also unblocks the real multi-tool `filament_cost` e2e that ticket 179
had to withdraw (its `multi_tool_print_prices_each_tool_slot_and_zero_fills`
test — restore it against `resources/cube_4color.3mf` with four price slots
once the fixture slices again).

## Answer

**Resolved 2026-11-30 by direct implementation (wayfinder session
ses_dd5340f4effeb7s5SLoJzK9RF7), no packet: the work was a config-wire adapter
chain in `slicer-config`/`slicer-ir`, not new geometry.** The real Orca 3MF
slices again, the withdrawn multi-tool `filament_cost` e2e is restored, and
both items' spellings are pinned by tests.

### What was actually wrong — four defects, all in ingest → resolution

Item 1 was not one rejection but a chain of four; each had to be fixed before
the fixture sliced. Every root cause was read from canonical before editing
(map Workflow).

1. **Percent wire required a trailing `%`.** Canonical
   `ConfigOptionPercent::deserialize` (`Config.hpp`) parses the magnitude with
   *"the trailing % … optional"*, so `"100"` and `"100%"` are the same percent.
   The port's `parse_percent` (`crates/slicer-config/src/ingestion.rs`) demanded
   the suffix, so Orca's bare `fan_max_speed: ["100", …]` could not be coerced;
   tolerant ingestion retained the `List`, and `validate_extension`
   (`crates/slicer-config/src/resolution.rs`) unwrapped its first element to a
   `String` and rejected it as `expected Percent value, got String`. Fixed:
   `parse_percent` accepts the optional suffix, and `extract_percent_float`
   (`crates/slicer-ir/src/resolved_config.rs`, `sparse_infill_density`) accepts
   the bare form too.
2. **A `float_or_percent` literal `max` capped percent magnitudes.** The 3MF
   carries canonical's default `overhang_reverse_threshold: "50%"`, declared in
   `arachne-perimeters.toml` as `[0, 10] mm`. Canonical declares it
   `coFloatOrPercent` with `min = 0` and `max_literal = 20`, and applies it via
   `get_abs_value(extrusion_width)` (`PerimeterGenerator.cpp`): the upper bound
   constrains the *literal* form only. The scoped resolver applied the literal
   max to the raw magnitude (50 > 10) and aborted. Fixed with
   `check_extension_percent_magnitude` (min-only) for percent-form values on
   `float_or_percent` declarations; literals keep the max, and `percent`-typed
   declarations keep both sides (ticket 128's rule).
3. **Canonical's nullable `nil` sentinel reached modules as a vector.** Orca
   writes `filament_ironing_speed: ["nil", "nil", …]`
   (`ConfigOptionFloatsNullable::deserialize` maps `nil` to NaN; `is_nil()`
   reports an unset option). Nothing could coerce it, so the `List` was retained
   and `part-cooling` failed at `PostPass::LayerFinalization` with
   `config key 'filament_ironing_speed' is missing or not of type float`. Fixed
   in ingestion: an all-nil numeric declaration is dropped as unset, so the
   registry default (0.0 = "no override", which `part-cooling` already reads as
   the fallback to global `ironing_speed`) applies.
4. **Item 2 — `filament_cost` was typed `string-list`.** Canonical
   `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares it `coFloats`,
   so a numeric list is canonical spelling; the `string-list` row rejected
   `[25]` with `expected String value, got Int`. Retyped the `HOST_RUNTIME_KEYS`
   row to `float-list` (`crates/slicer-ir/src/resolved_config.rs`); `float-list`
   ingestion parses the 3MF string wire (`["25"]`) per element, so both spellings
   work, and the consumer already read it through `extract_float_list`
   (`crates/slicer-runtime/src/run.rs`). `filament_colour` / `extruder_colour`
   stay `string-list` and strict.

### Reconciliation of the e2e (item 1's open question)

The ticket asked whether `cube_painted_e2e_tdd.rs` was red or hidden by an
environmental delta. **Measured on the stashed pre-fix tree: red, no delta.**
`cargo xtask test --summary -p slicer-runtime --test e2e painted_cube_3mf_reaches_paint_segmentation`
failed 0/1 at the test's `assert!(painted_outcome.success)` — the same
config-resolution abort reproduced from the CLI. Ticket 179's session ran only
the `m73_progress_tdd` binary, so the red e2e was never observed. Post-fix the
same command passes.

### Evidence (all 2026-11-30; outputs tee'd to `target/test-output.log`)

| check | pre-fix | post-fix |
|---|---|---|
| `pnp_cli slice --model resources/cube_4color.3mf --module-dir modules/core-modules` (no config) | exit 1, `config key 'fan_max_speed': expected Percent value, got String` | exit 0, 125 layers, `toolchange_count: 340`, `fatal_error_count: 0`, `degraded: false` |
| `pnp_cli slice --model resources/calicat.stl --config {"filament_cost":[25]}` | exit 1, `config key 'filament_cost': expected String value, got Int` | exit 0; with `filament_density` also set, `; filament cost = 0.17` / `; total filament cost = 0.17` |
| `pnp_cli slice … cube_4color.3mf --config {"filament_cost":["25","15.99","0","0"]}` | (blocked by item 1) | `; filament used [g] = 1.70, 35.29, 56.20, 90.66`; `; filament cost = 0.04, 0.56, 0.00, 0.00`; `; total filament cost = 0.61` |
| `cargo test -p slicer-config` | — | 12 binaries, 115 tests, 0 failed |
| `cargo test -p pnp-cli --test m73_progress_tdd` | — | 8/8 (incl. the three new cases and the restored multi-tool regression) |
| `cargo test -p slicer-gcode --test m73` | — | 11/11 (no behaviour edit) |
| `cargo xtask test --summary -p slicer-runtime --test e2e painted_cube_3mf_reaches_paint_segmentation` | FAILED 0/1 | PASS |
| `cargo test -p slicer-runtime --test e2e` (full binary, 178 cases) | — | first run 176 passed / 1 failed (the pre-existing padding shadow below); after that fix **177 passed, 0 failed, 1 ignored** |

### A second pre-existing red the full e2e surfaced, fixed here

The full binary also failed `wedge_per_region_config_delivery_structural_canary`
with `ORCA_CONFIG_PADDING rows must not name a registry key … shadowing rows:
["fan_cooling_layer_time", "reduce_fan_stop_start_freq"]`. Cause: wayfinder
ticket 161's part-cooling port declared both keys in `part-cooling.toml`, while
their padding rows in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`)
stayed. The table's own contract says a row a loaded module declares has been
removed, because the registry already emits the real effective value; the
assertion is exactly that contract. Removed the two rows (no test or assertion
changed). Ticket 161's gates were the slicer-gcode binaries and the pnp-cli m73
e2e, so it never observed this red.

### New regressions (named per the working rules)

- `typed_scope_ingestion_tdd.rs`:
  `declared_percent_accepts_canonical_bare_magnitude_string`,
  `tolerant_percent_vector_coerces_first_element_and_warns`,
  `nullable_nil_vector_is_unset_and_dropped`.
- `resolver_validation_tdd.rs`:
  `float_or_percent_literal_max_does_not_cap_a_percent_magnitude` (both the
  accepted percent forms and the still-rejected literal).
- `resolved_config.rs` unit tests:
  `sparse_infill_density_accepts_bare_numeric_string`.
- `m73_progress_tdd.rs`: `filament_cost_accepts_numeric_list_spelling`,
  `real_orca_3mf_metadata_slices_with_zero_config`, and the restored
  `multi_tool_print_prices_each_tool_slot_and_zero_fills` (asserts the
  unrounded-total formula from the emitted grams, not the sum of rounded slots).

Test edits made outside new cases: the `filament_cost` row type in
`registry_census_tdd.rs` and the AC-12 authored value in
`resolved_config_view_tdd.rs` follow the retype (both now `Float` lists); the
restored multi-tool test's first total assertion was corrected in-session
(rounded-slot sum → unrounded formula) after it failed at 0.61 vs 0.60.

### Divergences and deferrals (Rule 9)

- **Recorded leniency (no DEV row):** the nil drop applies to every numeric
  scalar declaration, while canonical throws on `nil` for a *non-nullable*
  option. The port has no per-key nullability model; the drop is the same
  leniency `validate_extension` already documents for a scalar `nil` on a float,
  now applied at the typing authority so the value cannot reach a reader
  untyped. A future ticket that models canonical nullability would narrow it.
- **Ticket 140 stays open, but its five named e2e cases are green** (this fix's
  root cause was the same strict-extractor class). What 140 still owns is
  honouring the vectors per ADR-0075's model; this ticket deliberately types a
  scalarly-declared key from the vector's first element (the documented
  `get_at(0)` leniency) rather than building the per-tool view.
- **Ticket 178** (per-filament ironing overrides) is untouched: this ticket only
  makes the nil wire non-fatal; the override values themselves still ride
  packet 54's `for-tool` view.
- **[185](185-overhang-reverse-threshold-dead-read-and-bound.md) — filed, not
  fixed (Rule 9).** Grounding defect 2 showed `overhang_reverse_threshold` is a
  declared *dead* read on the arachne holder (`let _ = …require_abs_value(…)`),
  its literal `max = 10.0` is tighter than canonical's `max_literal = 20`, its
  default `0.0` is canonical's "always reverse" while canonical defaults to
  `50%`, and its base is the nozzle diameter where canonical uses
  `line_width`. Under Rule 1 the key either drives the reversal or leaves the
  manifest; the ticket decides which.

