# 184 — Typed config resolution rejects real/canonical wire spellings (`fan_max_speed` 3MF metadata; `filament_cost` numeric lists)

Type: task
Status: open
Assignee: —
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
