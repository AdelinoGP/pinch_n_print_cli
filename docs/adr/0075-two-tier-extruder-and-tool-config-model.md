# ADR-0075 — Two-tier Extruder and Tool configuration model with registry-driven Orca array explosion

## Status

Accepted (2026-11-27). Settled in [ticket 125](../specs/orca-feature-gap/issues/125-rule-per-tool-config-model.md) (orca-feature-gap); **implemented** by packet [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (authored under [ticket 171](../specs/orca-feature-gap/issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)). Landed: `ConfigScope::Extruder(u32)` and the `extruder_config:<u32>:<key>` wire key, reconciled `vector_scope` with tolerant-ingestor array explosion, host-computed `tool_count` / `extruder_count` / `filament_map` topology (`resolve_tool_topology`), scalar `ResolvedConfig::filament_density` with the `RegionMapIR` `4.0.0` bump, `nozzle_diameter` and `filament_map` promoted to `HOST_RUNTIME_KEYS`, unified unpainted-region tool identity in `execute_region_mapping_inner`, and the `config-view.for-tool` / `for-extruder` plus `host-services.{tool-count,extruder-count,extruder-for-tool}` surface across WIT, the native SDK and the guest macros.

Extends [ADR-0067](./0067-unified-config-schema-registry.md) (adds reconciled `vector_scope` schema metadata), [ADR-0068](./0068-config-scope-is-a-wire-encoding.md) (adds `ConfigScope::Extruder(u32)` and `extruder_config:<u32>:<key>`), and [ADR-0069](./0069-scope-eligibility-is-a-per-key-deny-list.md) (adds `"extruder"` to `ALLOWED_DENIED_SCOPES`).

## Context

`config-scope-resolution` (ADRs 0067–0069) established sparse-delta `ConfigScope::Tool(u32)` resolution, `resolve_scope_stack`, and two-pass `ExpansionContext::tool_bases`, retiring the legacy `overlay_resolved` allowlist. However, five structural gaps blocked per-filament (Tier D) and multi-nozzle / per-extruder feature parity with OrcaSlicer:

1. **Orca array collapse:** `ConfigIngestor::tolerant` (`crates/slicer-config/src/ingestion.rs`) collapses every JSON array on a scalar-declared key to element `0` (`coerce_scalar_list`), discarding tools/extruders `1..N`. Meanwhile `filament_density` was a one-off `Vec<f64>` field on `ResolvedConfig` (`crates/slicer-ir/src/resolved_config.rs`).
2. **Missing hardware axis:** OrcaSlicer separates physical **extruders** (nozzle hardware: `nozzle_diameter`, `extruder_offset`, `extruder_printable_area`, `min_layer_height`/`max_layer_height`, `nozzle_type`, `extruder_ams_count`, `nozzle_volume_type`) from logical **tools / filaments** (material slots: temperatures, flow, ramming, shrink) and links them via `filament_map`. `ConfigScope` had only `Tool(u32)`.
3. **Split unpainted tool identity:** `LayerSelection` (`crates/slicer-wasm-host/src/selection.rs`) and `layer_executor` (`crates/slicer-runtime/src/layer_executor.rs`) derive unpainted region tools from `extensions["extruder"]`, while `execute_region_mapping_inner` (`crates/slicer-core/src/algos/region_mapping.rs`) inspects only the `("material", PaintValue::ToolIndex(n))` paint chain.
4. **Module-boundary blindness:** `host-services::tool-count()` (`crates/slicer-wasm-host/src/host.rs`) derived its count from declared-filtered `filament_density`, returning `1` for every core module; cross-tool stages had no way to query another tool's or extruder's config through the module's schema whitelist.
5. **Manifest-only `nozzle_diameter`:** Host code (`ExpansionContext`, `run_slice_shared`, `support_analysis_producer`, `paint_segmentation`) depended on `nozzle_diameter`, which was declared only in seven core-module manifests rather than a host channel.

## Decision

### 1. Hybrid model: two-tier sparse scopes + registry-driven array explosion

Per-tool and per-extruder keys remain **scalar-typed** in `ConfigSchemaRegistry` and `ResolvedConfig` — they are never widened to `Vec<T>` struct fields with `_for(tool)` accessors. Only genuinely whole-vector or relational keys (`flush_volumes_matrix`, `printable_area`, `filament_colour`, `extruder_colour`, `machine_max_*` normal/stealth pairs, `filament_map`, `fill_authored_coloring`, `post_process`) remain list-typed.

### 2. Two-tier scope stack and wire encoding

Add `ConfigScope::Extruder(u32)` alongside `ConfigScope::Tool(u32)`:

- **Precedence:** `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`. Placing `Extruder(e)` immediately below `Tool(f)` keeps hardware defaults and filament overrides adjacent at the tail of resolution: once a region's tool `f` is known (including via object/modifier `extruder` or `material` paint), `e = filament_map(f)` is resolved, `Extruder(e)` applies the physical toolhead layer, and `Tool(f)` applies filament overrides on top.
- **Wire encoding (ADR-0068):** `extruder_config:<u32>:<key>` joins `tool_config:<u32>:<key>` as a flat wire prefix decoded once at ingestion into `ConfigScope::Extruder(u32)`. Malformed prefixes are fatal `ConfigIngestionError::MalformedScopeKey`.
- **Scope eligibility (ADR-0069):** Add `"extruder"` to `ALLOWED_DENIED_SCOPES` (`crates/slicer-config/src/lib.rs`) with `EXTRUDER_CAPABLE_SCOPES` (denying `object`, `layer_range`, `modifier`, `paint_semantic`, and `tool` where appropriate, or permitting `tool` override when a filament may override a toolhead default).

### 3. Registry-driven Orca array explosion (`vector_scope`)

Extend `RegistryEntry` (and host/manifest schema declarations) with a reconciled attribute **`vector_scope: "none" | "tool" | "extruder"`** (default `"none"`; disagreement across declarers is a load error, matching `type` and enum domain reconciliation under ADR-0067). `SCOPE_FILAMENT` / `SCOPE_PRINTER` remain purely GUI preset-routing labels with no runtime indexing semantics.

During tolerant flat-map ingestion (`ConfigIngestor::tolerant`):

- When a scalar-typed key has `vector_scope = "tool"` or `"extruder"` and receives a JSON array `arr`:
  - **Empty array `[]`:** treated as unset with an `IngestionWarning` (matching Orca's optional unset vectors).
  - **Non-empty array `arr[0..N]`:** `arr[0]` populates **`Global` only** (not `scope(0)`), and each `arr[i]` for `i >= 1` populates `ConfigScope::Tool(i)` or `ConfigScope::Extruder(i)`. Keeping `arr[0]` at `Global` prevents array element `0` from clobbering `Object` / `LayerRange` / `Modifier` / `PaintSemantic` overrides on regions using tool/extruder `0`, while still preserving the full array length `N` for count derivation.
  - **Explicit scoped prefix precedence:** an explicitly authored `tool_config:<idx>:<key>` or `extruder_config:<idx>:<key>` (including index `0`) always wins over an array-exploded value at the same key/scope.
- When `vector_scope = "none"`, scalar keys keep tolerant collapse-to-element-0 (preserving `machine_max_*` normal/stealth pairs), and `*-list` keys remain whole lists.
- Strict `ConfigIngestor::new` (per-object and modifier deltas) continues rejecting arrays on scalar-declared keys as fatal `ConfigIngestionError::TypeMismatch`.

### 4. `filament_map`, `tool_count`, and `extruder_count`

- **`filament_map`:** Orca's 1-based `coInts` vector (`["1", "1", "2"]`) is converted at ingest into a 0-based `Vec<u32>` and validated against `extruder_count` (index `0` in 1-based input or any index `> extruder_count` is a fatal validation error).
- **Unauthored fallback (canonical `Print::get_extruder_id` semantics):**
  - When `extruder_count == 1` (single-extruder / SEMM / single-nozzle AMS): every tool `0..tool_count` maps to `Extruder(0)`.
  - When `extruder_count > 1` and `filament_map` is unauthored: tool `f` maps 1:1 to `Extruder(f)`, with fatal validation if `tool_count > extruder_count` without an authored `filament_map`.
- **Host-computed counts:** `tool_count` and `extruder_count` (each minimum `1`) are computed once host-side during scope resolution from configured scopes, exploded vector lengths, referenced object/modifier/paint tools, and `filament_map` — completely decoupled from `filament_density` and from per-module declaration whitelists.

### 5. `filament_density` migration and `nozzle_diameter` home

- **`filament_density`:** Migrate immediately from its one-off `Vec<f64>` field on `ResolvedConfig` to scalar + `ConfigScope::Tool(u32)` (`vector_scope = "tool"`), bumping the `RegionMapIR` wire version (`crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`) so zero hybrid `Vec` per-tool exceptions remain.
- **`nozzle_diameter`:** Promote its authoritative declaration into `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `type = "float"`, default `0.4`, `vector_scope = "extruder"`, stored in `ResolvedConfig.extensions`), and retire the raw `config_source.get("nozzle_diameter")` straggler in `run_slice_shared` (`crates/slicer-runtime/src/run.rs`). Two-pass `ExpansionContext` (`crates/slicer-config/src/lib.rs`) carries both `extruder_bases` and `tool_bases` so per-extruder `nozzle_diameter` drives Phase-B automatic width expansion.

### 6. Unpainted-region tool identity

Unify tool-identity resolution across prepass and layer execution: `execute_region_mapping_inner` (`crates/slicer-core/src/algos/region_mapping.rs`) derives each region's tool index via the same priority as `LayerSelection` / `layer_executor` (`("material", PaintValue::ToolIndex(n))` paint chain → `extensions["extruder"]` → `0`), and `resolve_runtime_scopes` (`crates/slicer-runtime/src/run.rs`) precomputes `target_configs` for all object- and modifier-referenced tools alongside painted and configured tools.

### 7. Module-boundary WIT & SDK surface

Expose host-resolved per-tool and per-extruder config without changing any stage function signatures:

- **`slicer:common/host-services`** (`crates/slicer-schema/wit/deps/common.wit`):
  - `tool-count: func() -> u32` (now backed by host-computed `tool_count`, truthful for every module).
  - `extruder-count: func() -> u32`.
  - `extruder-for-tool: func(tool-index: u32) -> option<u32>` (exposes the resolved `filament_map`).
- **`slicer:config/config-types.config-view`** (`crates/slicer-schema/wit/deps/config.wit`):
  - `for-tool: func(tool-index: u32) -> option<config-view>` (resolved with `Extruder(filament_map(t)) < Tool(t)` and filtered by the calling module's own declared `[config.schema]` whitelist).
  - `for-extruder: func(extruder-index: u32) -> option<config-view>` (resolved with `Extruder(e)` and filtered by the same whitelist).
  - `get-float-list: func(key: string) -> option<list<f64>>` and `get-string-list: func(key: string) -> option<list<string>>` (plus fail-closed `require_float_list` / `require_string_list` on Rust `ConfigView` in `crates/slicer-ir/src/slice_ir.rs`) for genuinely whole-vector keys.

## Considered options

- **Direct `Vec<T>` fields with `_for(tool)` accessors** (following `filament_density`): rejected because it duplicates scope composition across 50+ keys, bypasses ADR-0068's sparse deltas and `ExpansionContext`, and forces guests to re-implement Orca array-fallback logic.
- **Single unified `Tool(u32)` axis without `Extruder(u32)`**: rejected because multi-nozzle / AMS grouping features (`filament_map`, `extruder_ams_count`, `nozzle_volume_type`, `extruder_variant_list`, `extruder_offset`, `extruder_printable_area`) require a distinct physical-extruder layer independent of filament slot count.
- **Putting `arr[0]` into `ConfigScope::Tool(0)` / `Extruder(0)`**: rejected because `Extruder`/`Tool` sit above `Object`/`LayerRange`/`Modifier`/`PaintSemantic`, so an array's element `0` would silently override per-object or modifier overrides on regions using tool `0`.
- **Inferring explosion axis from `SCOPE_FILAMENT` / `SCOPE_PRINTER` or `denied_scopes`**: rejected because `machine_max_*` is `@printer` yet a normal/stealth pair (not per-extruder), `filament_colour` is `@filament` yet a whole list, and module manifests do not carry preset-routing scope markers.
- **Keeping `filament_density: Vec<f64>` for `RegionMapIR` 3.0.0 compatibility**: rejected in favor of migrating it immediately with a clean `RegionMapIR` version bump so the codebase carries one uniform per-tool model with no legacy `Vec` exception.

## Consequences

- **Positive:** One uniform, fail-closed, schema-driven model covers all 47 deferred Tier D per-filament keys and all 12 re-filed per-extruder / multi-nozzle tickets (`119`, `136`–`139`, `141`–`147`); every stage world gains per-tool and per-extruder lookup without signature churn; unpainted objects receive identical tool-scoped geometry and emission.
- **Negative / Costs:** Requires a `RegionMapIR` wire version bump (plus updated versioned-decode fixture/migration test), a WIT interface bump across `slicer:config` and `slicer:common` with a guest WASM rebuild (`cargo xtask build-guests`), and a dedicated implementation spec packet ([ticket 171](../specs/orca-feature-gap/issues/171-author-packet-two-tier-extruder-and-tool-config-model.md)) before downstream per-filament and per-extruder packets can author against the new seams.
