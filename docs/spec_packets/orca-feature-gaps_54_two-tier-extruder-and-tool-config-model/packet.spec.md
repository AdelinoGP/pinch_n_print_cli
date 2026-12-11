---
packet: orca-feature-gaps_54_two-tier-extruder-and-tool-config-model
status: draft
---

# Two-tier Extruder and Tool configuration model

## Goal

Implement [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md): extend the sparse-delta configuration architecture with `ConfigScope::Extruder(u32)` below `ConfigScope::Tool(u32)` linked by `filament_map`, add registry-driven `vector_scope` Orca array explosion, compute `tool_count` and `extruder_count` host-side, migrate `ResolvedConfig::filament_density` to scalar `Option<f64>` with a `RegionMapIR` major bump, promote `nozzle_diameter` to `HOST_RUNTIME_KEYS`, unify unpainted-region tool identity in `execute_region_mapping_inner`, and expose host-filtered per-tool/per-extruder `ConfigView` queries and `host-services` topology accessors across WIT and the native SDK.

## Why

`config-scope-resolution` (ADRs 0067–0069) replaced the legacy `overlay_resolved` allowlist with `ConfigScope::Tool(u32)` sparse `ScopeDelta`s, `resolve_scope_stack`, and two-pass `ExpansionContext::tool_bases`. Five structural gaps still block per-filament (Tier D) and multi-nozzle / per-extruder feature parity (the open re-filed tickets `119`, `136`–`139`, `141`–`147` and the deferred Tier D keys in `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md`):

1. `ConfigIngestor::tolerant` (`crates/slicer-config/src/ingestion.rs::coerce_scalar_list`) collapses every JSON array on a scalar-declared key to element `0`, discarding tools/extruders `1..N`, while `filament_density` remains a one-off `Vec<f64>` exception on `ResolvedConfig`.
2. `ConfigScope` has no `Extruder(u32)` tier or `filament_map` indirection separating physical toolhead/nozzle hardware (`nozzle_diameter`, `extruder_offset`, `extruder_printable_area`, `min/max_layer_height`) from logical filament slots.
3. `execute_region_mapping_inner` (`crates/slicer-core/src/algos/region_mapping.rs`) derives `chain_tool_index` solely from the `("material", PaintValue::ToolIndex(n))` paint chain, ignoring `extensions["extruder"]` even though `LayerSelection`, `dispatch`, and `layer_executor` already read it for unpainted objects.
4. `host-services::tool-count()` (`crates/slicer-wasm-host/src/host.rs::derive_tool_count`) reads declared-filtered `filament_density` and therefore returns `1` for every core module; cross-tool stages (`PostPass`, `PrePass`) have no schema-whitelisted way to inspect another tool's or extruder's config, and `ConfigView` lacks typed list getters.
5. `nozzle_diameter` is declared only in seven core-module manifests while host code depends on it (`run_slice_shared` even reads raw `config_source.get("nozzle_diameter")`), and `DefaultGCodeEmitter::emit_from_reconciled_layers` (`crates/slicer-gcode/src/emit.rs`) computes E-axis `filament_area` from global `resolved_config.filament_diameter` rather than the active tool's `filament_diameter`.

Ticket 125 settled the complete architectural model in [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md). Implementing these coupled IR, config, region-mapping, WIT, host, SDK, and emitter seams in one coherent packet unblocks every downstream per-filament and per-extruder ticket without intermediate shims.

## Scope

- In:
  - `ConfigScope::Extruder(u32)`, wire prefix `extruder_config:<u32>:<key>`, precedence `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`, `"extruder"` in `ALLOWED_DENIED_SCOPES` / `PER_REGION_SCOPES`, and `EXTRUDER_CAPABLE_SCOPES`.
  - Reconciled `VectorScope` (`none` | `tool` | `extruder`) schema attribute on `ConfigFieldEntry`, `HostConfigKey`, `HostRuntimeKey`, manifest `[config.schema]` parsing, and `RegistryEntry` (fatal load error on disagreement across declarers).
  - `ConfigIngestor::tolerant` array explosion for `VectorScope::Tool` and `VectorScope::Extruder` scalar keys (`arr[0]` → `Global` only; `arr[1..N]` → `scope(i)`; explicit scoped prefix wins; empty `[]` warns and is unset; strict `ConfigIngestor::new` keeps rejecting arrays on scalar keys; `machine_max_*` stays `VectorScope::None`); tagging existing per-filament and per-extruder scalar keys.
  - Declaring `filament_map` in `HOST_RUNTIME_KEYS` (Orca 1-based `int-list` → 0-based `Vec<u32>` with fatal bounds validation against `extruder_count`, plus canonical unauthored fallback: `extruder_count == 1` → all tools map to `Extruder(0)`; `extruder_count > 1` → 1:1 validated).
  - Host-computed `tool_count` and `extruder_count` (each minimum `1`) during scope resolution, decoupled from `filament_density` and module whitelists.
  - Migrating `ResolvedConfig::filament_density` from `Vec<f64>` to `Option<f64>` (`cli_opt`, `VectorScope::Tool`, `TOOL_CAPABLE_SCOPES`), bumping `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` major version, updating the legacy `3.0.0` decode shim in `region_map_versioned_decode_tdd.rs`, and reconstructing multi-element `CONFIG_BLOCK` values for `vector_scope` keys in `ConfigSchemaRegistry::config_block_map`.
  - Promoting `nozzle_diameter` to `HOST_RUNTIME_KEYS` (`float`, default `"0.4"`, `VectorScope::Extruder`, `EXTRUDER_CAPABLE_SCOPES`, stored in `ResolvedConfig.extensions`), adding `ExpansionContext::extruder_bases`, retiring `run_slice_shared`'s raw `config_source.get("nozzle_diameter")` read, fixing `DefaultGCodeEmitter`'s per-tool E-axis `filament_diameter`, fixing `machine-gcode-emit.toml`'s `nozzle_diameter` description (`coFloats`), and closing `DEV-168` clause (c) via `slicer_sdk::host::extruder_count() > 1`.
  - Unifying unpainted-region tool identity in `execute_region_mapping_inner` (`("material", PaintValue::ToolIndex(n))` → `extensions["extruder"]` → `0`) and precomputing `target_configs` in `resolve_runtime_scopes` for all object- and modifier-referenced tools.
  - WIT & SDK boundary: `slicer:config/config-types.config-view` gains `for-tool`, `for-extruder`, `get-float-list`, `get-string-list`; `slicer:common/host-services` gains `extruder-count`, `extruder-for-tool` and truthful `tool-count`; `slicer_ir::ConfigView` gains `for_tool`, `for_extruder`, `get_float_list`, `get_string_list`, `require_float_list`, `require_string_list`; `#[slicer_module]` (`__slicer_adapt_config`) and native dispatch hydrate child views and topology scope identically; guest WASM rebuild and normative docs updates.
- Out:
  - Declaring or wiring the deferred Tier D per-filament keys (queued in ticket `172`).
  - `filament_map_mode` and OrcaSlicer's multi-nozzle AMS filament-grouping / variant-routing engine (`FilamentGroup`, `extruder_variant_list`, `extruder_ams_count`, `master_extruder_id`, `nozzle_volume_type` — tickets `136`, `142`, `143`, `146`, `147`).
  - Per-extruder geometry/offset/nozzle features (`extruder_offset`, `extruder_printable_area`, `extruder_printable_height`, `nozzle_type`/`hrc`/`volume`, `min_layer_height`, `max_layer_height`, `precise_z_height` — tickets `119`, `136`, `137`, `141`, `144`, `145`).
  - Bed-temperature selection and ooze prevention (tickets `138`, `139`).
  - Changing `machine_max_*` stride-2 normal/stealth pair semantics (`MachineLimitPair` stays `VectorScope::None`).

## Depends on

None. (`config-scope-resolution` ADRs 0067–0069 and ticket 162's `overlay_resolved` deletion are already landed on HEAD; [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md) is accepted.)

## Design notes

### Key `vector_scope` classification on existing live keys

Only keys that canonical OrcaSlicer declares as per-filament or per-extruder vectors receive a non-`None` `vector_scope`:

- `VectorScope::Tool` (per-filament): `filament_diameter`, `filament_density`, `filament_max_volumetric_speed`, `filament_flush_temp`, `filament_flush_volumetric_speed`, `nozzle_temperature_range_high`.
- `VectorScope::Extruder` (per-extruder): `nozzle_diameter`, `retract_length`, `enable_pressure_advance`, `pressure_advance`.
- `VectorScope::None` (default): all other keys — including `machine_max_*` (`MachineLimitPair` normal/stealth pairs), whole-list keys (`filament_map`, `filament_colour`, `extruder_colour`, `filament_cost`, `printable_area`, `flush_volumes_matrix`, `fill_authored_coloring`, `post_process`, `machine_max_acceleration_retracting`), and print-scope scalars.

Note on `retract_length`, `enable_pressure_advance`, `pressure_advance`: OrcaSlicer declares these on the extruder (`coFloats`/`coBools`, with optional filament overrides). Under `Global < … < Extruder(e) < Tool(f)`, setting `vector_scope = VectorScope::Extruder` explodes Orca's printer-extruder arrays into `Extruder(e)` while keeping `"tool"` **admitted** (`denied_scopes = &["object", "layer_range", "modifier", "paint_semantic"]` — i.e., `TOOL_CAPABLE_SCOPES` admits both `extruder` and `tool`!), so an explicit `tool_config:<f>:retract_length` or `tool_config:<f>:pressure_advance` still overrides the extruder default cleanly. Conversely, hardware-only `nozzle_diameter` uses `EXTRUDER_CAPABLE_SCOPES = &["object", "layer_range", "modifier", "paint_semantic"]` (admitting `global`, `extruder`, and `tool` for backward compatibility with existing `tool_config:1:nozzle_diameter` tests — or verify existing tests in `automatic_value_expansion_tdd.rs` before denying `tool` on `nozzle_diameter`!). Specifically: `crates/slicer-runtime/tests/integration/automatic_value_expansion_tdd.rs` and `crates/slicer-config/tests/scope_eligibility_tdd.rs` explicitly test `tool_config:1:nozzle_diameter` and `AC1_TOOL_CAPABLE`; therefore `EXTRUDER_CAPABLE_SCOPES` denies `object`, `layer_range`, `modifier`, `paint_semantic` while keeping `extruder` and `tool` statable (with `Extruder(e) < Tool(f)` precedence), whereas `WHOLE_PRINT_ONLY_SCOPES` adds `"extruder"` so whole-print keys cannot be stated at `extruder` scope either.

### Element-0 array explosion invariant (`arr[0] → Global` only)

In `ConfigIngestor::tolerant`:
- Given a scalar key with `vector_scope = Tool` (or `Extruder`) and authored `ConfigValue::List(items)`:
  - If `items.is_empty()`: emit `IngestionWarning::UntypedValue` (or dedicated empty-vector warning) and record nothing (unset).
  - If `!items.is_empty()`: record `observed_tool_vector_len = max(observed_tool_vector_len, items.len())` (or `observed_extruder_vector_len`); coerce `items[0]` and insert into `ConfigScope::Global` **only if** an explicit `Global` scalar was not already authored; for every `i >= 1`, coerce `items[i]` and insert into `ConfigScope::Tool(i)` (or `ConfigScope::Extruder(i)`) **only if** no explicit `tool_config:<i>:<key>` (or `extruder_config:<i>:<key>`) was authored.
  - Because `items[0]` lands in `Global` and **never** in `Tool(0)` / `Extruder(0)`, an object/layer-range/modifier/paint override on a region using tool `0` is never clobbered by array element `0`. Meanwhile, explicit `tool_config:0:<key>` / `extruder_config:0:<key>` still writes into `Tool(0)` / `Extruder(0)` and retains full top-of-stack precedence.

### `filament_map`, `tool_count`, and `extruder_count` invariants

- `extruder_count = max(1, max_explicit_extruder_scope_idx + 1, max_observed_extruder_vector_len)`.
- `tool_count = max(1, max_explicit_tool_scope_idx + 1, max_observed_tool_vector_len, max_referenced_model_or_paint_tool_idx + 1, authored_filament_map.len())`.
- If `filament_map` is authored (Orca 1-based `int-list`): every element `v` must satisfy `1 <= v <= extruder_count` (fatal `ResolutionError::InvalidFilamentMap` otherwise), converting to 0-based `v - 1`. Any trailing tool index `f >= authored_filament_map.len()` up to `tool_count` falls back per canonical (`0` when `extruder_count == 1`, else fatal if unmapped on multi-extruder).
- If `filament_map` is unauthored: when `extruder_count == 1`, every tool `0..tool_count` maps to `Extruder(0)`; when `extruder_count > 1`, `tool_count <= extruder_count` is validated (fatal `ResolutionError::UnmappedMultiExtruderTools` if `tool_count > extruder_count` without `filament_map`) and tool `f` maps 1:1 to `Extruder(f)`.

### `filament_density: Option<f64>` and `RegionMapIR` wire bump

Migrating `ResolvedConfig::filament_density` from `Vec<f64>` to `Option<f64>` (`cli_opt @filament "filament_density"`) preserves two locked behaviours:
- Unauthored `filament_density` stays `None` → omitted from `to_config_map` and `gcode_weight_grams` stays absent in `SliceEvent` progress output (`crates/slicer-runtime/tests/integration/progress_events_tdd.rs`).
- Authored `filament_density = ["1.24", "1.27"]` explodes `1.24` → `Global` and `1.27` → `Tool(1)` (with `tool_count = 2`); `run_slice_shared`, `DefaultGCodeEmitter`, and `m73` read per-tool density from `tool_configs[t].filament_density.or(default_resolved_config.filament_density)`.

Because `ResolvedConfig` is serialized positionally in `RegionMapIR` via `postcard`, changing `filament_density`'s field type changes the wire layout and requires bumping `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` (`crates/slicer-ir/src/slice_ir.rs`) from `3.0.0` to `4.0.0`. The frozen `3.0.0` postcard fixture (`crates/slicer-ir/tests/fixtures/region_map_v3_0_0/`) stays untouched on disk; `LegacyResolvedConfig` in `region_map_versioned_decode_tdd.rs` keeps `filament_density: Vec<f64>` and lifts `legacy.filament_density.first().copied()` into `ResolvedConfig::filament_density`, verifying byte-level backward decoding alongside a current-version round-trip test.

### `CONFIG_BLOCK` serialization for multi-tool / multi-extruder `vector_scope` keys

`ConfigSchemaRegistry::config_block_map` (`crates/slicer-config/src/lib.rs`) gains access to resolved `tool_configs` and `extruder_configs` (or a dedicated sibling `config_block_map_with_scopes`): for any key with `vector_scope == Tool` when `tool_count > 1` (or `Extruder` when `extruder_count > 1`) whose values are present across tools/extruders, it emits a `ConfigValue::List` of the resolved per-tool/per-extruder values so `serialize_config_block` renders canonical comma-separated lines (`; filament_density = 1.24,1.27`, `; nozzle_diameter = 0.4,0.6`). Single-tool/single-extruder runs remain byte-identical.

### Native ↔ WASM `ConfigView` and `host-services` parity

`#[slicer_module]` (`crates/slicer-macros/src/lib.rs::__slicer_adapt_config`) eagerly adapts WIT `config-view` into `slicer_ir::ConfigView`, which both WASM and native integrated modules receive. To keep both legs identical:
- `slicer_ir::ConfigView` gains `tool_views: BTreeMap<u32, ConfigView>` and `extruder_views: BTreeMap<u32, ConfigView>` (default empty; non-recursive — child views carry empty child maps), with `for_tool(&self, tool_index: u32) -> Option<&ConfigView>` and `for_extruder(&self, extruder_index: u32) -> Option<&ConfigView>`, plus `get_float_list` / `get_string_list` / `require_float_list` / `require_string_list`.
- On WIT (`config.wit` + `common.wit`, both unversioned shared deps), `config-view` adds `for-tool`, `for-extruder`, `get-float-list`, `get-string-list`, and `host-services` adds `extruder-count` and `extruder-for-tool`. On the host, `HostExecutionContext` stores `tool_count`, `extruder_count`, `filament_map`, and pre-filtered `tool_config_fields` / `extruder_config_fields` (filtered by the calling module's `[config.schema]` whitelist via `project_declared_config_view`).
- On `wasm32`, `__slicer_adapt_config` queries `host_services::tool_count()` / `extruder_count()` and hydrates `tool_views` / `extruder_views` via `wit_cfg.for_tool(t)` / `wit_cfg.for_extruder(e)` for the root view only. On native, `slicer-wasm-host`'s native dispatch attaches the exact same pre-filtered child views to `ConfigView` and installs a thread-local `ToolTopologyGuard` (`crates/slicer-sdk/src/host.rs`) so `slicer_sdk::host::{tool_count, extruder_count, extruder_for_tool}` return identical results in native integrated mode and unit tests.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number. *(Note: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` sits outside the active workspace sandbox in this authoring session; all canonical citations below come from previously verified oracle groundings committed in tickets 28, 39, 47, 90, 118, and `crates/slicer-ir/src/resolved_config.rs`. Re-verify against `OrcaSlicerDocumented/` during implementation if any edge detail is ambiguous.)*

- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `Print::get_extruder_id` / `Print::get_filament_maps`: 1-based `filament_map` (`coInts`, default `{1}`) mapping filament slot → physical extruder id, with single-extruder degenerate returning `0`.
- `OrcaSlicerDocumented/src/libslic3r/Extruder.cpp` `Extruder::extruder_id` / `Extruder::filament_density` / `Extruder::filament_diameter`: per-filament indexing via `get_at(m_id)` and `filament_map.get_at(m_id) - 1`.
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `init_common_params` / `init_fff_params`: declares `nozzle_diameter` (`coFloats`), `filament_diameter` (`coFloats`), `filament_density` (`coFloats`), `retract_length` (`coFloats`), `enable_pressure_advance` (`coBools`), `pressure_advance` (`coFloats`), `filament_max_volumetric_speed` (`coFloats`), `filament_flush_temp` (`coInts`), `filament_flush_volumetric_speed` (`coFloats`), `filament_map` (`coInts`), and `machine_max_*` (stride-2 normal/stealth `coFloats`).
- `OrcaSlicerDocumented/src/libslic3r/PrintApply.cpp`: filament overrides compose last over print/object/extruder settings.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `GCode::process_layer`: `is_multi_extruder` is `nozzle_diameter.size() > 1` (closes `DEV-168` clause (c) via `host-services::extruder-count() > 1`).

## Acceptance criteria

- **AC-1** `ConfigScope::Extruder(u32)` decodes `extruder_config:<u32>:<key>` in `decode_wire_key`, and `resolve_scope_stack` composes scopes in exact precedence `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)` with `Extruder(e)` selected via resolved `filament_map`. `cargo test -p slicer-config --test scope_resolution_tdd -- extruder_and_tool_precedence`
- **AC-2** `ConfigIngestor::tolerant` explodes Orca JSON arrays on `VectorScope::Tool` and `VectorScope::Extruder` scalar keys so `arr[0]` writes to `Global` only (preserving object/modifier overrides on tool/extruder `0`), `arr[1..N]` writes to `Tool(1..N)` / `Extruder(1..N)`, explicit `tool_config:` / `extruder_config:` overrides win over array elements, and `machine_max_*` (`VectorScope::None`) keeps its stride-2 `MachineLimitPair` decoding unchanged. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- vector_scope_explosion`
- **AC-3** `filament_map` converts 1-based Orca `int-list` (`["1", "1", "2"]`) to 0-based `[0, 0, 1]`, maps all tools to `Extruder(0)` when unauthored with `extruder_count == 1`, and maps 1:1 `Tool(f) → Extruder(f)` when unauthored with `extruder_count > 1` and `tool_count <= extruder_count`. `cargo test -p slicer-config --test scope_resolution_tdd -- filament_map_`
- **AC-4** `nozzle_diameter` is registered in `HOST_RUNTIME_KEYS` (`float`, default `"0.4"`, `VectorScope::Extruder`), `ExpansionContext::extruder_bases` expands `base_key = "nozzle_diameter"` per extruder (`nozzle_diameter = ["0.4", "0.6"]` yields `0.45` mm on extruder 0 and `0.675` mm on extruder 1 for `line_width = 0`), and `run_slice_shared` has zero raw `config_source.get("nozzle_diameter")` reads. `cargo test -p slicer-runtime --test integration -- automatic_value_expansion_tdd`
- **AC-5** `ResolvedConfig::filament_density` is scalar `Option<f64>` (`None` when unauthored, keeping `gcode_weight_grams` absent in progress events; per-tool values resolved from `tool_configs` when authored as `["1.24", "1.27"]`), `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` is major-bumped above the frozen `3.0.0` fixture, the frozen `3.0.0` fixture still decodes cleanly through `LegacyResolvedConfig`, and current-version round-trip preserves scalar `filament_density`. `cargo test -p slicer-ir --test region_map_versioned_decode_tdd`
- **AC-6** An unpainted object assigned `extensions["extruder"] = 1` resolves `ConfigScope::Extruder(filament_map(1))` and `ConfigScope::Tool(1)` in `execute_region_mapping_inner` (receiving tool 1's `line_width` / `nozzle_diameter`), matching painted regions and `LayerSelection`. `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd -- unpainted_extruder_resolves_tool_scope`
- **AC-7** `DefaultGCodeEmitter::emit_from_reconciled_layers` computes per-move E-axis extrusion length using the active tool's `filament_diameter` (a 2-tool print with `filament_diameter = ["1.75", "2.85"]` emits distinct E-deltas per mm proportional to `(1.75/2.85)^2` across tools 0 and 1). `cargo test -p slicer-gcode --test gcode_emit_tdd -- per_tool_filament_diameter_drives_e_axis`
- **AC-8** `host-services::tool-count()`, `extruder-count()`, and `extruder-for-tool(u32)` return host-computed topology on both WASM and native integrated dispatch for a core module that does **not** declare `filament_density`; `machine-gcode-emit` uses `extruder_count() > 1` for its `is_multi_extruder` timelapse gate (closing `DEV-168` clause (c)). `cargo test -p slicer-wasm-host --test contract -- host_services_tdd` and `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd`
- **AC-9** `config-view.for-tool(u32)`, `config-view.for-extruder(u32)`, `get-float-list`, and `get-string-list` work identically on WASM guests and native integrated modules, returning only keys declared in that module's `[config.schema]` whitelist (`require_float_list` / `require_string_list` fail closed on missing or wrong-typed keys). `cargo test -p slicer-wasm-host --test contract -- typed_config_boundary_tdd` and `cargo test -p slicer-sdk --features test --test host_wrappers_tdd`
- **AC-10** Multi-tool `CONFIG_BLOCK` emission reconstructs comma-separated per-tool/per-extruder values for `vector_scope` keys (e.g., `filament_density = 1.24,1.27`, `nozzle_diameter = 0.4,0.6`) while keeping single-tool slices unchanged. `cargo test -p slicer-runtime --test integration -- gcode_header_thumbnail_config_blocks_tdd`
- **AC-N1** Two declarers disagreeing on a key's `vector_scope` fail `assemble_registry` with `RegistryLoadError::VectorScopeDisagreement`. `cargo test -p slicer-config --test registry_assembly_tdd -- vector_scope_disagreement_is_fatal`
- **AC-N2** Malformed `extruder_config:` wire keys fail ingestion with `ConfigIngestionError::MalformedScopeKey`; a `WHOLE_PRINT_ONLY_SCOPES` key stated at `extruder_config:0:<key>` fails with `ResolutionError::ScopeDenied`; strict `ConfigIngestor::new` (per-object / modifier deltas) rejects a JSON array on a scalar key with `ConfigIngestionError::TypeMismatch`. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- extruder_wire_and_strict_rejections`
- **AC-N3** An empty array `[]` on a `vector_scope` key emits an `IngestionWarning` and leaves the key unset rather than panicking or fabricating a `0` default. `cargo test -p slicer-config --test typed_scope_ingestion_tdd -- empty_vector_scope_array_warns_and_unsets`
- **AC-N4** Out-of-bounds `filament_map` entries (`0` or `> extruder_count` in 1-based input) and unauthored `filament_map` when `tool_count > extruder_count > 1` fail fatally with `ResolutionError::InvalidFilamentMap` / `ResolutionError::UnmappedMultiExtruderTools`. `cargo test -p slicer-config --test scope_resolution_tdd -- invalid_filament_map_is_fatal`
- **AC-N5** Calling `config-view.for-tool(t)` / `for-extruder(e)` for an out-of-range index returns `None`, and calling it for an in-range index never leaks keys absent from the calling module's manifest `[config.schema]` whitelist. `cargo test -p slicer-wasm-host --test contract -- typed_config_boundary_tdd`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo test -p slicer-ir --test region_map_versioned_decode_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_contract --test scheduler_integration 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd --test m73 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-sdk --features test --test host_wrappers_tdd --test test_support_config_view_builder_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract -- host_services_tdd typed_config_boundary_tdd authored_coloring_grant_and_strip_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- wit_drift_detection_tdd resolved_config_view_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- automatic_value_expansion_tdd gcode_header_thumbnail_config_blocks_tdd progress_events_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code; rebuild with `cargo xtask build-guests` after WIT/IR/SDK/guest changes, then re-verify exit `0`)
- Closure gate (only after every narrow command above is green): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/02_ir_schemas.md` § `IR 4 — RegionMapIR` and § `IR Versioning Contract`: document the major bump for scalar `ResolvedConfig::filament_density: Option<f64>` and note the `3.0.0` legacy decode fixture. Check: `rg -q 'filament_density.*Option<f64>|4\.0\.0' docs/02_ir_schemas.md`
- `docs/03_wit_and_manifest.md` § `` `deps/config.wit` ``, § `` `host-api.wit` ``, and § `Module Manifest Schema (TOML)`: document `config-view.{for-tool,for-extruder,get-float-list,get-string-list}`, `host-services.{extruder-count,extruder-for-tool}`, truthful host-computed `tool-count`, `extruder_config:<u32>:<key>`, `"extruder"` in `denied_scopes`, and `vector_scope = "none" | "tool" | "extruder"`. Check: `rg -q 'vector_scope' docs/03_wit_and_manifest.md && rg -q 'for-extruder' docs/03_wit_and_manifest.md`
- `docs/05_module_sdk.md` § `` `slicer-sdk` Crate ``: document `ConfigView::{for_tool, for_extruder, get_float_list, get_string_list, require_float_list, require_string_list}` and `slicer_sdk::host::{tool_count, extruder_count, extruder_for_tool}` (including native thread-local topology scope parity). Check: `rg -q 'extruder_for_tool' docs/05_module_sdk.md`
- `docs/config/host-keys.toml`: add `nozzle_diameter` and `filament_map` under `[host_runtime]` (and update `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` accordingly). Check: `rg -q 'nozzle_diameter' docs/config/host-keys.toml && rg -q 'filament_map' docs/config/host-keys.toml`
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` and verify `cargo xtask gen-config-docs --check` is clean.
- `docs/DEVIATION_LOG.md` (`DEV-168`): mark clause (c) closed now that `extruder-count()` reaches `machine-gcode-emit`. Check: `rg -q 'DEV-168.*clause \(c\) closed|extruder_count' docs/DEVIATION_LOG.md`
- `docs/adr/0075-two-tier-extruder-and-tool-config-model.md`: update `Status` line from "not yet implemented" to cite this packet once implemented. Check: `rg -q 'orca-feature-gaps_54_two-tier-extruder-and-tool-config-model' docs/adr/0075-two-tier-extruder-and-tool-config-model.md`

## Open questions

None. All design choices were settled in ticket 125 and recorded in [ADR-0075](../../adr/0075-two-tier-extruder-and-tool-config-model.md).

## Deviations

### Step 1

- `"extruder"` was added to every core-module manifest deny list that contains `"tool"`, not only the seven `nozzle_diameter` manifests. Without it, module-only whole-print keys stay statable per extruder (AC-N2). `whole_print_denials_include_extruder_in_every_manifest_and_registry_entry` (`crates/slicer-config/tests/scope_eligibility_tdd.rs`) enforces this.
- External modules: a third-party manifest with the old five-scope deny list leaves that key statable per extruder, and a third-party `selector = true` field with that list now fails to load (`RegistryLoadError::SelectorStatablePerRegion`). Step 6 docs must say so.
- A module's `vector_scope = "none"` cannot be told apart from an omitted one, so `reconcile_vector_scope` (`crates/slicer-config/src/lib.rs`) treats it as unstated. A host declaration's `none` is authoritative: a module giving a host key a `tool` or `extruder` axis is fatal.
- The Design notes say `retract_length`, `enable_pressure_advance` and `pressure_advance` carry the tool-capable deny list. Only `retract_length` does; the other two have no denials and were left that way.
- `default = 0.4` stays in the module `nozzle_diameter` declarations, so each raises `ModuleDefaultForHostKey`. `nozzle_diameter` is also seeded as 0.4 when no module is loaded.
- `docs/config/host-keys.toml` was not edited; it stays in Step 6.
- **Open for Step 2:** `filament_map` used to be dropped as an unknown key and is now kept. A value that is not a list of integers gets an ingestion warning; whether resolution then rejects it is unchecked.
