# 154 asset — Re-grounding config-scope assumptions (`ADRs 0067–0070`) against the merged tree

Produced by [ticket 154](./154-reground-config-scope-assumptions-on-map-and-open-tickets.md).
Verified directly against the merged tree at `8821b30f` (`origin/master` `4dcc2e32` + tickets `151`/`162`/`163`).
Every symbol, count, and behaviour below was read from primary sources in the tree; counts are ledger facts — re-derive before relying on them after further commits.

---

## Executive summary & Map Note dispositions (for [ticket 156](./156-reconcile-map-notes-stale-warnings-and-remaining-open-tickets.md))

| Target | Pre-realignment premise | Current tree reality (`8821b30f`) | Disposition |
| --- | --- | --- | --- |
| **Map Note — manifest `default =` dead for `ResolvedConfig` plain keys** | `ConfigBoundsIndex::schema_defaults` only back-filled `percent`/`float_or_percent`; plain host defaults came from `ResolvedConfig::default()`. | **Still true for all host-declared keys** (now formalized by ADR-0067 across three host channels: `ResolvedConfig`, `SPEED_KEYS`, `HOST_RUNTIME_KEYS`, with load warning `RegistryWarning::ModuleDefaultForHostKey`). **Retired for non-host module keys:** `seed_registry_defaults` now seeds every wire type (`bool`..`string-list`) into `ResolvedConfig.extensions`. | **Rewrite, keep warning** (retire obsolete `ConfigBoundsIndex::schema_defaults` explanation). |
| **Map Note — `ConfigView::from_declared` silent-drop hazard** | Undeclared reads silently hit `.unwrap_or(...)` fallbacks via `ConfigView::from_declared` whitelisting. | `project_declared_config_view` → `ConfigView::from_declared` **still whitelists** by manifest schema (encapsulation), now fed exclusively from `&ResolvedConfig`. **Silent fallback is retired across core modules** by fail-closed `ConfigView::require_*` + `seed_registry_defaults` + contract tests `guest_config_reads_are_declared` and `guest_config_literal_fallback_census_is_zero`. | **Keep & narrow** (encapsulation stands; cite `require_*` and contract tests). |
| **Map Note — Per-tool config axis & [118](./118-asset-per-tool-config-inventory.md) / [125](./125-rule-per-tool-config-model.md)** | `resolve_per_tool_configs` + `overlay_resolved` (29-of-83 narrowing, suspected precedence bug); emitter read 2 per-tool keys. | `resolve_per_tool_configs` and `overlay_resolved` are **deleted** (`config-scope-resolution` + ticket `162`). Replaced by `ConfigScope::Tool(u32)` sparse `ScopeDelta`s, `resolve_scope_stack`, and two-pass `ExpansionContext::tool_bases`. Emitter now reads **4** per-tool keys. **Still open for 125:** Orca `coFloats`/`coInts`/`coBools` vector explosion, unpainted-region tool identity (`extensions["extruder"]` is not read by `execute_region_mapping_inner`), module per-tool/list `ConfigView` surface + `tool-count()` (`filament_density` still has 0 core declarers), separate extruder axis, and `nozzle_diameter` home. | **Rewrite Map Note & update 125 premises** (retire 126/`overlay_resolved` blocker; keep 125 HITL ruling). |
| **Open ticket [128](./128-percent-key-numeric-spelling-units-mismatch.md)** | Bare JSON numbers pass percent bounds (`[10, 125]`) but reach `ConfigView::get_abs_value` as absolute values; `"100%"` skips bounds; host `[speeds]` reject `%`. | **Partially fixed:** `type = "percent"` keys ARE fixed at ingestion (`coerce_value` turns `Int`/`Float` → `Percent`). **Still broken:** `bridge_density` and `internal_bridge_density` are mis-typed `float_or_percent` in manifests, so `100` and `100.0` BOTH reach the guest as `100.0` (100× over-dense) while `1.0` fails `min = 10.0`. Percent **`max`** bounds are still skipped by `check_extension_percent` / `check_percent_scalar` (only `min` is checked, though `"5%"` IS now rejected on `min`). In `[speeds]`, 4 of 6 keys (`overhang_1_4_speed..4_4`) plus `internal_bridge_speed` now work; `initial_layer_travel_speed` and `wipe_speed` still reject `%`. | **Keep open; narrow & update 128 premises.** |
| **Open ticket [132](./132-author-packet-config-block-reader-contract.md)** | Full packet needed for Half A (bool/enum spelling) + Half B (threading manifest defaults to `run_postpass_with_thumbnail` + resolving 3 multi-module disagreements + updating magic `95` canary). | **Half A ALREADY LANDED** (`f0d46bb4`: `1`/`0` bools + `translate_appendix_enum` + `ORCA_CONFIG_ALIAS_KEYS` in `serialize_config_block`). **Half B MOSTLY LANDED:** `ConfigSchemaRegistry::config_block_map` is wired from `run_pipeline_fork` → `run_postpass_with_thumbnail` → `ThumbnailAwareSerializer`; `assemble_registry` resolves all 3 disagreements; e2e canary derives `expected` from the registry (no magic `95`). **Residual scope:** accepted-pair count vs `PrintConfigDef` (PnP-only keys can fill `emitted.len() >= 96` early), upgrading the raw-line `>= 80` test, `ORCA_CONFIG_PADDING` anti-drift test, and doc/comment cleanup (`silent_mode` 5th `config_block = false` key). | **Demote from large packet to narrow audit/direct-fix candidate** (update 132 premises). |
| **Open ticket [140](./140-e2e-pressure-advance-vector-ingest-regression.md)** | 5 e2e tests red on `cube_4color.3mf` vector keys (`enable_pressure_advance`, `pressure_advance`, `filament_flush_temp`, `filament_flush_volumetric_speed`). | **Closed by `44e10bcb` + `ConfigIngestor::tolerant`:** all 4 keys use `extract_*_or_first`, all 17 overlapping `cube_4color.3mf` list keys in `ResolvedConfig` are vector-tolerant, and `ConfigIngestor::tolerant`'s `coerce_scalar_list` coerces any scalar-declared `List` to element 0 with `IngestionWarning::UntypedValue`. Of the 5 named tests, 2 were retired in `1d40113f` and the 3 surviving tests pass (verified below). Residual per-filament multi-element vector ingestion belongs to [125](./125-rule-per-tool-config-model.md). | **Ready to close** in its own session (record resolution; hand multi-element vector ingest to 125). |

---

## 1. Map Note: "A manifest `default =` is DEAD for any plain-typed key that also exists as a `ResolvedConfig` field"

### Verified mechanism on the merged tree

1. **Host-channel precedence is now explicit and loud (ADR-0067).**
   - `HostChannels::from_live` (`crates/slicer-config/src/lib.rs`) gathers all three host declaration channels:
     - `ResolvedConfig::host_config_keys()` (`crates/slicer-ir/src/resolved_config.rs`): 72 `cli` / `cli_opt` fields (56 `cli` + 16 `cli_opt`, plus an extra default-less `wall_loops` row);
     - `SPEED_KEYS` (`crates/slicer-ir/src/feedrate.rs`): 26 host feedrate keys;
     - `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`): 27 runtime/export/selector keys.
   - `assemble_registry` (`crates/slicer-config/src/lib.rs`) reconciles host declarations ahead of module declarations (sorted by `module_id`). Whenever `host_declaration.is_some()`, **`entry.default` is taken unconditionally from the host declaration**, and every module declaration that also states a `default` emits **`RegistryWarning::ModuleDefaultForHostKey { key, module_id }`**.
2. **`resolve_scope_stack` never lets a seeded extension overwrite a typed `ResolvedConfig` field.**
   - `resolve_scope_stack` (`crates/slicer-config/src/resolution.rs`) initializes `let mut config = ResolvedConfig::default();`, applies scope deltas (`Global` → `Object` → `LayerRange` → `Modifier` → `PaintSemantic` → `Tool`), and then calls `seed_registry_defaults(registry, &mut config)`.
   - `seed_registry_defaults` explicitly skips any key whose canonical identity is in `ResolvedConfig::typed_field_keys()` (because `ResolvedConfig::to_config_map` merges `extensions` last, so seeding a typed field into `extensions` would shadow the struct field). Thus for any typed `ResolvedConfig` field, `ResolvedConfig::default()` remains the sole unauthored default.
3. **What changed for non-host (module-only) keys — the old `schema_defaults` limitation is gone in production.**
   - Pre-2026-11, `ConfigBoundsIndex::schema_defaults` (`crates/slicer-scheduler/src/config_resolution.rs`) only back-filled `percent` and `float_or_percent` manifest defaults.
   - Today, `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`) parses and seeds **every** non-selector, non-wildcard, non-typed-field registry key that carries a `default` — across all wire types (`bool`, `int`, `float`, `string`, `enum`, `percent`, `float_or_percent`, `int-list`, `float-list`, `string-list`) via `parse_registry_default` — into `ResolvedConfig.extensions` using `or_insert` (lowest precedence, below every authored delta, and before Phase-B `expand_automatic_values`).
   - `ConfigBoundsIndex::schema_defaults` still exists inside `prepare_scoped_config` (`crates/slicer-scheduler/src/config_resolution.rs`) solely for the legacy flat-map compatibility adapter `resolve_config`; production `run_slice_shared` (`crates/slicer-runtime/src/run.rs`) does not call `prepare_scoped_config` and resolves directly through `resolve_scope_stack`.

### Exact disposition for Map Note (applied by ticket 156)

**Rewrite, do not retire.**
- Keep the operational rule: *before asserting a default matches canonical, check whether the key is declared by any of the three host channels (`ResolvedConfig::default()`, `FeedrateConfig::default()`, `HOST_RUNTIME_KEYS`) — a module manifest `default =` on a host-owned key is documentation-only and raises `RegistryWarning::ModuleDefaultForHostKey`.*
- Retire the obsolete explanation citing `resolve_global_config` and `ConfigBoundsIndex::schema_defaults` ("holds `percent`/`float_or_percent` fields only"): for non-host module keys, `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`) now seeds every declared wire type into `ResolvedConfig.extensions`.

---

## 2. Map Note: "`ConfigView::from_declared` whitelists by the module's schema keys"

### Verified mechanism on the merged tree

1. **Whitelisting is still enforced on every live path — now exclusively from `&ResolvedConfig`.**
   - `bind_module_config_view(module: &LoadedModule, resolved: &ResolvedConfig)` and `project_declared_config_view(resolved: &ResolvedConfig, declared_keys)` (`crates/slicer-scheduler/src/execution_plan.rs`) take **`&ResolvedConfig` only** (raw `HashMap` binding was removed; pinned at compile time by `build_live_execution_plan` in `crates/slicer-wasm-host/src/execution_plan_live.rs` and `signature_sentinel` in `crates/slicer-runtime/tests/contract/resolved_config_view_tdd.rs`).
   - `project_declared_config_view` builds `resolved.to_config_map()`, projects legacy alias keys from canonical values only for modules that declare the legacy spelling, expands `prefix:*` wildcards, and filters via **`ConfigView::from_declared`** (`crates/slicer-ir/src/slice_ir.rs`).
   - The only implicit grants outside `[config.schema]` are `support_type` and `support_family` for modules holding a `support-family:*` claim (`bind_module_config_view`).
   - Both per-region dispatch paths reuse the exact same projection: `config_for` (`crates/slicer-wasm-host/src/selection.rs`) and `native_region_config` (`crates/slicer-wasm-host/src/marshal/native.rs`).
2. **The old silent-fallback hazard is neutralised across all core modules (`config-scope-resolution_06_resolved-config-view`).**
   - `ConfigView` (`crates/slicer-ir/src/slice_ir.rs`) now provides fail-closed **`require_bool` / `require_int` / `require_float` / `require_string` / `require_abs_value`**, returning `Result<_, ConfigReadError>` (which names the missing/mistyped key and converts to a fatal `ModuleError`).
   - Because `seed_registry_defaults` materializes every declared default into `ResolvedConfig.extensions` prior to binding, declared keys with defaults are guaranteed present in the bound `ConfigView`, eliminating the need for `.unwrap_or(<literal>)` fallbacks.
   - Two contract tests in `crates/slicer-runtime/tests/contract/resolved_config_view_tdd.rs` enforce both halves across all `modules/core-modules/*/src/**/*.rs`:
     - `guest_config_reads_are_declared`: every string-literal key read through a `ConfigView` getter or wrapper must appear in that guest's own manifest `[config.schema]` (or be `support_type`/`support_family` on a `support-family:` claimant).
     - `guest_config_literal_fallback_census_is_zero`: bans `.unwrap_or(<literal>)` chains on config reads in core modules.
   - **Residual hazard:** `ConfigView::from_declared` still drops undeclared keys by design (module encapsulation, `resolved_config_view_tdd::resolved_binding_preserves_module_encapsulation`). Any *external/community* module or test helper calling `get_*().unwrap_or(...)` without declaring the key in its manifest would still hit a silent fallback; in core modules, CI catches it statically and `require_*` catches it fatally at runtime.

### Exact disposition for Map Note (applied by ticket 156)

**Keep and narrow.** Update the note to say:
- `project_declared_config_view` → `ConfigView::from_declared` still enforces the per-module manifest whitelist, now always projected from a resolved `&ResolvedConfig`.
- Core modules are now protected against the silent-fallback failure mode by `seed_registry_defaults`, fail-closed `ConfigView::require_*`, and the `resolved_config_view_tdd` contract gates (`guest_config_reads_are_declared`, `guest_config_literal_fallback_census_is_zero`); any new packet adding a core-module read must declare the key in the owning manifest and use `require_*` (no `.unwrap_or(<literal>)` fallback).

---

## 3. Map Note & Ticket `118` / `125` — Per-tool config model (gates 12 open refiled tickets: `119`, `136`–`147`)

### Updated per-stage inventory (superseding stale sections of [118-asset-per-tool-config-inventory.md](./118-asset-per-tool-config-inventory.md))

#### Stage 1 — Ingest
- **3MF sidecar (`parse_project_settings_json` / `read_3mf_project_settings`, `crates/slicer-model-io/src/loader.rs`):** No longer calls `classify_declared_key` or `coerce_string_to_config_value`. Preserves authored JSON shapes verbatim (`String` stays `String`, `Array` stays `List` of `String`/`Number`).
- **Manifest-first typed ingestion (`load_live_modules_for_plan_manifest_first`, `crates/slicer-wasm-host/src/execution_plan_live.rs`):** Assembles `ConfigSchemaRegistry` from all discovered modules + `HostChannels::from_live()`, then runs **`ConfigIngestor::tolerant(&assembly.registry)`** (`crates/slicer-config/src/ingestion.rs`) once over the flat config map.
- **`tool_config:<u32>:<key>` wire decoding (`decode_wire_key`, `crates/slicer-config/src/ingestion.rs`):** Decoded once at ingestion into `ConfigScope::Tool(u32)` inside `ScopedConfig.deltas`. Malformed keys (non-numeric index or wrong arity) are now a **fatal `ConfigIngestionError::MalformedScopeKey`** instead of silently skipped.
- **Orca per-filament/per-extruder lists (`coerce_scalar_list`, `crates/slicer-config/src/ingestion.rs`):** For any scalar-declared registry key authored as a `ConfigValue::List` (e.g. `"filament_diameter": ["1.75", "2.85"]`, `"pressure_advance": ["0.02", "0.04"]`, `"nozzle_diameter": ["0.4", "0.6"]`), `ConfigIngestor::tolerant` coerces the value to **element 0's typed scalar** and emits `IngestionWarning::UntypedValue`. Only `float-list` / `int-list` / `string-list` keys (`filament_density`, `printable_area`, `filament_colour`, `extruder_colour`, `filament_cost`, `machine_max_*`, `fill_authored_coloring`, `post_process`) keep their `List` shape.
  - Note: `merge_model_scopes` (`crates/slicer-runtime/src/run.rs`) uses **strict** `ConfigIngestor::new(&registry)` for per-object (`ObjectMesh.config.data`) and modifier (`ModifierVolume.config_delta.fields`) deltas, where a list for a scalar key is a fatal `ConfigIngestionError::TypeMismatch`.

#### Stage 2 — Resolution & automatic-value expansion
- **`resolve_per_tool_configs` and `overlay_resolved` are BOTH deleted:**
  - `resolve_per_tool_configs` was retired by `config-scope-resolution` (ADR-0068).
  - `ResolvedConfig::overlay_onto`, `__drc_overlay_arms!`, `overlay_resolved`, and all `host_config: None` overlay branches were deleted by [ticket 162](./162-delete-production-dead-overlay-engine.md) (`8821b30f`).
- **Unified sparse-delta resolution (`resolve_scope_stack`, `crates/slicer-config/src/resolution.rs`):**
  - Canonical precedence is **`Global < Object < LayerRange < Modifier < PaintSemantic < Tool`**.
  - Because each scope holds a sparse `ScopeDelta` (authored keys only), **both defects of `overlay_resolved` are eliminated by construction**: (a) all non-denied keys (all 72 `cli`/`cli_opt` fields + all registered extension keys) compose cleanly at `ConfigScope::Tool(u32)`, and (b) a global value never clobbers a paint-semantic override when a tool delta overrides an unrelated key.
  - Scope eligibility (`ConfigSchemaRegistry::admission_set`, ADR-0069): five keys explicitly declare `TOOL_CAPABLE_SCOPES` (denied at `object`/`layer_range`/`modifier`/`paint_semantic`, allowed at `global` and `tool`): `filament_density`, `filament_diameter`, `filament_max_volumetric_speed`, `nozzle_diameter`, `retract_length` (pinned by `AC1_TOOL_CAPABLE` in `crates/slicer-config/tests/scope_eligibility_tdd.rs`). Whole-print-only keys (the 26 `SPEED_KEYS`, 10 `machine_max_*`, `printable_area`, `disable_m73`, `gcode_xy_decimals`, `use_relative_e_distances`, `thumbnail_path`, `wall_generator`, `gcode_add_line_number`, `post_process`) deny `"tool"`. All other keys have `denied_scopes = []` and are statable at `tool` scope.
- **Two-pass `ExpansionContext::tool_bases` interaction with `expand_automatic_values`:**
  - `resolve_runtime_scopes` (`crates/slicer-runtime/src/run.rs`) runs a two-pass resolution:
    1. Pass 1 builds `seed_context` (`nozzle_diameter_mm` from authored global `nozzle_diameter` or reconciled registry default `0.4`, empty `tool_bases`) and resolves `preliminary_default` and `preliminary_tools[tool_index]` for every `ConfigScope::Tool(n)` present in `scoped.deltas`.
    2. `build_expansion_context(&preliminary_default, &preliminary_tools)` extracts every absolute numeric key from each `preliminary_tools[n].to_config_map()` into **`ExpansionContext::tool_bases: BTreeMap<u32, BTreeMap<String, f64>>`**.
    3. Pass 2 resolves `default_config`, `tool_configs`, and every precomputed `(object_id, modifier_ids, paint_semantics, tool_index)` entry in `target_configs` (keyed by `resolved_target_key`, `crates/slicer-config/src/resolution.rs`) with `tool_index` spanning `None` plus `configured_tools ∪ painted_tools`.
  - Inside `ExpansionResolver::required_base` (`crates/slicer-config/src/lib.rs`), when `self.tool_index == Some(t)`, **`self.context.tool_bases.get(&t).and_then(|bases| bases.get(base_key))` is consulted first** (before the merged map or global `nozzle_diameter_mm`). Consequently, `tool_config:1:nozzle_diameter = 0.6` already drives Phase-B automatic expansion of `line_width = 0`, `support_line_width = 0`, and all `base_key = "nozzle_diameter"` percent widths for targets with `tool_index == Some(1)`.

#### Stage 3 — Runtime consumers & module surface
- **G-code emitter (`DefaultGCodeEmitter`, `crates/slicer-gcode/src/emit.rs`):** `self.tool_configs` (populated from `resolve_runtime_scopes` via `with_tool_configs` in `crates/slicer-runtime/src/run.rs`) now drives **four** per-tool decisions (up from 2 in ticket 118):
  1. `retract_length_for_tool(tool)` → `retract_length`;
  2. `pressure_advance_enabled_for_tool(tool)` / `pressure_advance_for_tool(tool)` → `enable_pressure_advance` & `pressure_advance`;
  3. Automatic volumetric speed (`resolve_extrusion_feedrate` / ADR-0072) → `tool_config.filament_max_volumetric_speed()`;
  4. `tool_diameters` map for `estimate_print` (and `stats_tool_diameters` in `crates/slicer-runtime/src/run.rs`) → `filament_diameter`. *(Note: E-axis extrusion length computation in `DefaultGCodeEmitter` still reads global `self.resolved_config.filament_diameter`, not per-tool.)*
- **Region mapping (`execute_region_mapping_inner`, `crates/slicer-core/src/algos/region_mapping.rs`):** Resolves per-region configs via `resolved_target_config_for_layer(..., chain_tool_index, ...)`, where `chain_tool_index` is extracted **solely** from `("material", PaintValue::ToolIndex(index))` in `chain`.
- **Module `ConfigView` & `tool-count()` (unchanged from ticket 118):**
  - `ConfigView` (`crates/slicer-ir/src/slice_ir.rs`) and WIT `HostConfigView` (`crates/slicer-wasm-host/src/host.rs`) still have **no `get_float_list` / `require_float_list` accessor** and **no per-tool lookup**.
  - `derive_tool_count` (`crates/slicer-wasm-host/src/host.rs`) still reads `filament_density` from declared-filtered module config, and **zero core-module manifests** under `modules/core-modules/` declare `filament_density` (verified across all 310 manifest entries). `tool-count()` therefore still returns `1` for every core module.
  - `parse_support_tool_selection` (`crates/slicer-runtime/src/run.rs`) also derives `tool_count` solely from `filament_density` length.

### Premise updates for [ticket 125](./125-rule-per-tool-config-model.md): answered vs genuinely open

| Sub-question in ticket 125 | Status | Grounded detail |
| --- | --- | --- |
| Blocker: `overlay_resolved` 29-of-83 narrowing & suspected precedence bug | **RETIRED** | Deleted (`config-scope-resolution` + ticket `162`). `ConfigScope::Tool(u32)` + `ScopeDelta` + `resolve_scope_stack` + `ExpansionContext::tool_bases` already cover every non-denied key with exact precedence. |
| **1. Orca `coFloats`/`coInts`/`coBools` vector ingest** (`tool_config:` explosion vs direct `Vec` fields vs hybrid) | **OPEN (HITL)** | Core ruling is unchanged and sharper: `ConfigScope::Tool(u32)` + `tool_bases` are already built, but **nothing explodes Orca arrays into `ConfigScope::Tool(i)`**. Today `ConfigIngestor::tolerant`'s `coerce_scalar_list` collapses every scalar-declared list to element 0 (dropping tools 1..N with an `UntypedValue` warning). Note also `SCOPE_FILAMENT` / `SCOPE_PRINTER` (`crates/slicer-ir/src/resolved_config.rs`) are still GUI preset-routing labels only, with zero runtime arity/indexing semantics. |
| **2. Unpainted-region tool identity** | **OPEN (HITL) — premise refined** | Ticket 118's claim that "unpainted objects have no tool identity" is now **partially untrue**: `extruder` is registered in `HOST_RUNTIME_KEYS` (`int`, `default: None`), populated by `crates/slicer-model-io/src/loader.rs` from 3MF `<metadata key="extruder">` into `ObjectMesh.config.data` / `ModifierVolume.config_delta`, and read by `LayerSelection` (`crates/slicer-wasm-host/src/selection.rs`), `dispatch.rs`, and `layer_executor.rs` (`resolved_role_tool`: material paint chain → `extensions["extruder"]` → 0). **The gap is specifically in region mapping:** `execute_region_mapping_inner` (`crates/slicer-core/src/algos/region_mapping.rs`) ignores `extensions["extruder"]` and derives `chain_tool_index` only from `("material", PaintValue::ToolIndex(n))`, so an unpainted object assigned to extruder 2 emits on tool 2 without receiving `ConfigScope::Tool(2)` geometry/config. |
| **3. Module per-tool surface & `tool-count()`** | **OPEN (HITL)** | Still no `get_float_list` / `require_float_list` or per-tool accessor on `ConfigView` / WIT `config-view`; `tool-count()` still returns `1` for every core module because zero core manifests declare `filament_density`. |
| **4. Separate extruder axis vs tool axis** | **OPEN (HITL)** | Still no extruder axis distinct from `ConfigScope::Tool(u32)`; no `extruder_printable_area` / `extruder_printable_height`. |
| **5. `nozzle_diameter` home** | **OPEN (HITL) — premise relaxed** | `nozzle_diameter` is still in `extensions` (not a `ResolvedConfig` field), declared `type = "float"`, `default = 0.4`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic"]` in 7 core manifests (`arachne-perimeters`, `classic-perimeters`, `machine-gcode-emit`, `traditional-support`, `tree-support-planner`, `tree-support`, `wave-overhangs`). Because `ConfigSchemaRegistry` reconciles it, `seed_registry_defaults` seeds `0.4`, and `ExpansionContext::tool_bases` carries per-tool `nozzle_diameter` via `ConfigScope::Tool(n)`, **moving it into `ResolvedConfig` is no longer strictly required for Option 1 (`tool_config:`)** — only for Option 2 (`Vec<f64>` direct modeling) or if host code should stop relying on loaded core manifests to define `nozzle_diameter`. *(Straggler: `run_slice_shared` in `crates/slicer-runtime/src/run.rs` still reads `config_source.get("nozzle_diameter")` directly for `support_line_width_mm` instead of reading `default_resolved_config` / `expansion_context.nozzle_diameter_mm`.)* |

---

## 4. Open ticket [128](./128-percent-key-numeric-spelling-units-mismatch.md) — Tracing all four JSON spellings (`100.0`, `1.0`, `100`, `"100%"`)

### End-to-end trace across `ConfigIngestor`, `validate_extension` / `ConfigBoundsIndex`, `expand_automatic_values`, and `ConfigView::get_abs_value`

`parse_cli_config_source` (`crates/slicer-scheduler/src/execution_plan.rs`) maps the four JSON spellings to:
- `100.0` → `ConfigValue::Float(100.0)`
- `1.0` → `ConfigValue::Float(1.0)`
- `100` → `ConfigValue::Int(100)`
- `"100%"` → `ConfigValue::String("100%")`

From there, behaviour splits sharply by **declared `field_type`** and **`base_key`**:

#### A. Declared `type = "percent"` (7 core-module keys, all `base_key = None`: `infill_wall_overlap`, `min_bead_width`, `min_feature_size`, `support_interface_flow`, `support_ironing_flow`, `top_bottom_infill_wall_overlap`, `wall_transition_length`)

| JSON | `ConfigIngestor::coerce_value` (`crates/slicer-config/src/ingestion.rs`) | `validate_extension` (`crates/slicer-config/src/resolution.rs`) & `ConfigBoundsIndex::check` | `expand_automatic_values` (`crates/slicer-config/src/lib.rs`) | `ConfigView::get_abs_value(key, base)` (`crates/slicer-ir/src/slice_ir.rs`) | Verdict |
| --- | --- | --- | --- | --- | --- |
| `100.0` | **`ConfigValue::Percent(100.0)`** | `check_extension_percent`: checks `min` ONLY (`max` skipped!) | Unchanged (`base_key = None`) | `100.0 / 100.0 * base = 1.0 * base` | **FIXED** for unit; `max` unenforced |
| `1.0` | **`ConfigValue::Percent(1.0)`** | `check_extension_percent`: checks `min` ONLY | Unchanged | `1.0 / 100.0 * base = 0.01 * base` (1%) | **FIXED** (bare number = percent, matches canonical) |
| `100` | **`ConfigValue::Percent(100.0)`** | `check_extension_percent`: checks `min` ONLY | Unchanged | `100.0 / 100.0 * base = 1.0 * base` | **FIXED** for unit; `max` unenforced |
| `"100%"` | **`ConfigValue::Percent(100.0)`** | `check_extension_percent`: checks `min` ONLY (no longer skips `min`!) | Unchanged | `100.0 / 100.0 * base = 1.0 * base` | **Consistent** (`min` now enforced; `max` still skipped) |

#### B. Declared `type = "float_or_percent"` with `base_key = None` — **including `bridge_density` and `internal_bridge_density`** (`rectilinear-infill.toml`, `wave-overhangs.toml`: `default = "100%"`, `min = 10.0`, `max = 125.0`, `base_key = None`; also `infill_anchor`, `infill_anchor_max`, `internal_bridge_speed`, `min_width_top_surface`, `overhang_reverse_threshold`)

| JSON (`bridge_density`, `base = 1.0`) | `ConfigIngestor::coerce_value` | `validate_extension` & `ConfigBoundsIndex::check` | `expand_automatic_values` | `ConfigView::get_abs_value(key, 1.0)` | Verdict |
| --- | --- | --- | --- | --- | --- |
| `100.0` | `FloatOrPercent { value: 100.0, is_percent: false }` | `check_extension_scalar`: `10 <= 100 <= 125` → **PASS** | Unchanged (`base_key = None`) | **`Some(100.0)`** (100× over-dense!) | **STILL BROKEN** |
| `1.0` | `FloatOrPercent { value: 1.0, is_percent: false }` | `check_extension_scalar`: `1.0 < 10.0` → **`OutOfRange` REJECT** | — | — | **STILL BROKEN** (fraction unusable) |
| `100` | `FloatOrPercent { value: 100.0, is_percent: false }` | `check_extension_scalar`: `10 <= 100 <= 125` → **PASS** | Unchanged | **`Some(100.0)`** (100× over-dense!) | **STILL BROKEN** (no longer accidental `1.0` fallback; now agrees with `100.0`) |
| `"100%"` | `FloatOrPercent { value: 100.0, is_percent: true }` | `check_extension_percent`: checks `min = 10` ONLY (`"5%"` now rejected; `"200%"` still passes!) | Unchanged | **`Some(1.0)`** | **Works**, `min` enforced, **`max = 125` still bypassed** |

#### C. Declared `type = "float_or_percent"` with `base_key = Some(...)` (13 keys: 9 line-width keys with `base_key = "nozzle_diameter"`, 4 `overhang_1_4_speed..4_4` keys with `base_key = "outer_wall_speed"`)

- Bare `Float`/`Int` → `FloatOrPercent { is_percent: false }` (genuinely absolute mm or mm/s; checked against `[min, max]` by `check_extension_scalar`; passes through `expand_automatic_values` unchanged except `line_width = 0` / `support_line_width = 0` sentinels).
- Percent `"100%"` → `FloatOrPercent { is_percent: true }` (checked against `min` only by `check_extension_percent` **before** expansion; then `expand_automatic_values` converts it to `FloatOrPercent { value: percent / 100.0 * base, is_percent: false }` **after** `validate_extension`, with **no post-expansion `max` check**).

#### D. Host `[speeds]` percent family (ticket 113 addendum in ticket 128)

Verified in `crates/slicer-ir/src/feedrate.rs`:
- **Fixed (5 of 6):**
  - `internal_bridge_speed` is now `ResolvedFloatOrPercent` (`FeedrateField::apply_raw_value` preserves `is_percent`) and resolves against `bridge_speed` via `resolve_internal_bridge_speed_mm` in `crates/slicer-gcode/src/emit.rs`.
  - `overhang_1_4_speed`..`overhang_4_4_speed` carry `wire_type: Some("float_or_percent")` in `SPEED_META` plus `base_key = "outer_wall_speed"` in `classic-perimeters.toml` / `arachne-perimeters.toml` / `overhang-classifier-default.toml`, so `expand_automatic_values` expands percent values to absolute mm/s before `FeedrateConfig::from_raw_config` reads `expanded_global_source`.
- **Still broken (2 of 6):** `initial_layer_travel_speed` (`ratio_over = travel_speed`) and `wipe_speed` (`ratio_over = travel_speed`) remain plain `f32` in `FeedrateConfig` with `SPEED_META = None` and no `base_key`; `FeedrateField::apply_raw_value` for `f32` silently ignores `is_percent: true`.

### Premise update for [ticket 128](./128-percent-key-numeric-spelling-units-mismatch.md)

`config-scope-resolution` **partially fixed** ticket 128:
1. **The class-wide bare-number vs percent coercion for `type = "percent"` IS ALREADY IMPLEMENTED** in `ConfigIngestor::coerce_value` (`crates/slicer-config/src/ingestion.rs`): bare `Int`/`Float` on a `percent` key becomes `ConfigValue::Percent(...)`, agreeing with canonical OrcaSlicer.
2. **The `bridge_density` / `internal_bridge_density` bug STILL REPRODUCES verbatim** — not because the architecture lacks percent coercion, but because `rectilinear-infill.toml` and `wave-overhangs.toml` mis-declare both canonical `coPercent` keys as `type = "float_or_percent"` instead of `type = "percent"` (changing their declared `type` to `"percent"` fixes all four spellings via `ConfigIngestor`, subject to checking module tests that pass `.float("internal_bridge_density", 0.5)` directly into `ConfigView` bypassing `ConfigIngestor`).
3. **Three concrete questions remain for ticket 128's ruling:**
   - Re-typing `bridge_density` / `internal_bridge_density` from `float_or_percent` → `percent` (and auditing any other `coPercent` keys mis-typed as `float_or_percent`).
   - Enforcing **`max` bounds** on pure `type = "percent"` keys (`check_extension_percent` / `check_percent_scalar` currently skip `max` unconditionally, defeating `max = 100.0` on `support_ironing_flow` and `max = 125.0` on `bridge_density`) and deciding whether `base_key`-backed `float_or_percent` keys should re-check `max` after Phase-B expansion.
   - Wiring `initial_layer_travel_speed` and `wipe_speed` (`crates/slicer-ir/src/feedrate.rs`) to accept percent spellings over `travel_speed` (matching `internal_bridge_speed` and `overhang_*_speed`).

---

## 5. Open ticket [132](./132-author-packet-config-block-reader-contract.md) — CONFIG_BLOCK contract with OrcaSlicer's reader

### What ALREADY LANDED on `master` (dramatically shrinking ticket 132)

1. **Half A (value spelling — bools & enums) ALREADY LANDED** in commit `f0d46bb4` (`fix(slicer-gcode): CONFIG_BLOCK renders OrcaSlicer wire literals (ticket 34)`):
   - `serialize_config_block` (`crates/slicer-gcode/src/serialize.rs`) renders `ConfigValue::Bool(b)` as `"1"`/`"0"` (not `"true"`/`"false"`).
   - Both `Bool` and `String` values pass through **`translate_appendix_enum`** (`crates/slicer-gcode/src/serialize.rs`), canonicalizing `wall_sequence`, `wall_generator` (`Classic`→`classic`, `Arachne`→`arachne`), `wall_direction`, `seam_position`, `dont_filter_internal_bridges`, and `enable_extra_bridge_layer`.
   - `ORCA_CONFIG_ALIAS_KEYS` (`resolution`, `support_material`, `spiral_mode`) and `escape_cstyle` (`\n`, `\r`, `\\`, `\"`) are implemented and tested.
2. **Half B (manifest-default derivation & threading) MOSTLY LANDED** via `config-scope-resolution`:
   - `ConfigSchemaRegistry::config_block_map(&self, resolved: &ResolvedConfig) -> BTreeMap<String, ConfigValue>` (`crates/slicer-config/src/lib.rs`) projects every non-omitted registered key present in `resolved.to_config_map()` (which already includes all host keys + all module manifest defaults seeded by `seed_registry_defaults`, including claim-losing modules!) plus `ResolvedConfig::typed_field_keys()` without a registry entry (`infill_type`). Unknown keys and `omit_from_config_block = true` keys are excluded.
   - `run_pipeline_fork` (`crates/slicer-runtime/src/run.rs`) computes `let config_block = registry.config_block_map(&config.default_resolved_config);` and passes `Some(&config_block)` straight into `run_postpass_with_thumbnail` (`crates/slicer-runtime/src/pipeline.rs`) → `ThumbnailAwareSerializer`. Ticket 132's old threading problem (*"`run_postpass_with_thumbnail` does not receive manifest state"*) **no longer exists**.
   - Multi-module default reconciliation is already settled deterministically by `assemble_registry` (`crates/slicer-config/src/lib.rs`, ADR-0067): host wins over module manifests (with `RegistryWarning::ModuleDefaultForHostKey`), else alphabetically-first module id wins. All three disagreements ticket 112 cited (`inner_wall_speed`, `line_width`, `outer_wall_speed`) are host-owned, so host defaults win deterministically. Module keys with no default dropped from 26 to **2** (`flush_volumes_matrix`, `printable_area`).
   - `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) was already scrubbed of the 4 viewer-consumed keys (`single_extruder_multi_material`, `ooze_prevention`, `printable_height`, `z_offset`) and the 4 non-Orca keys (`outer_wall_direction`, `infill_first`, `solid_infill_filament`, `top_fill_pattern`).
   - The e2e canary (`crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`) no longer pins the magic count `95`: it derives `expected` mechanically from `assemble_registry(&declarations, &HostChannels::from_live())` plus synthetic/alias keys and asserts exact key-set equality.

### What genuinely REMAINS for [ticket 132](./132-author-packet-config-block-reader-contract.md)

Ticket 132 is no longer a multi-crate architecture packet; its residual scope is a bounded audit + test-hardening task (candidate for **direct implementation** at claim time under the map's "Packets are for complex implementation only" rule):

1. **Measure Orca-accepted pairs & fix the floor gate:** `crates/slicer-runtime/tests/integration/gcode_header_thumbnail_config_blocks_tdd.rs` still asserts raw `key_count >= 80` lines instead of Orca-accepted pairs against `PrintConfigDef`. Worse, `serialize_config_block` breaks out of `ORCA_CONFIG_PADDING` at `emitted.len() >= 96` counting **all** emitted keys — including PnP-only keys (`top_fill_holder`, `support_layer_height_mm`, `arachne_min_feature_size`, etc.) that canonical `ConfigBase::load_from_gcode_file` does **not** count toward its ≥80 threshold. Classify the full emitted set against `PrintConfigDef` and ensure the ≥80 accepted-pair floor is guaranteed and tested.
2. **`ORCA_CONFIG_PADDING` anti-drift test:** Still missing. `ORCA_CONFIG_PADDING` still carries ~20+ rows that ARE now registered in `ConfigSchemaRegistry` (e.g. `seam_position`, `detect_thin_wall`, `enable_support`, `wall_loops`, `top_shell_layers`, `bottom_shell_layers`, `infill_direction`, `wall_generator`, `support_type`, `support_style`, `resolution`, `sparse_infill_density`, `skirt_loops`, `skirt_distance`, `brim_width`, `fuzzy_skin_*`, `wipe_tower_*`). On production runs `config_block_map` shadows them, so they don't drift there, but standalone `ThumbnailAwareSerializer` callers with empty `raw_config` still see hardcoded literals, and no test asserts that residual padding rows are live in `PrintConfigDef` and disjoint from registered keys.
3. **Minor hygiene:**
   - `docs/03_wit_and_manifest.md` states *"Exactly four keys carry explicit `config_block = false`"* — out of date by one: **`silent_mode`** (`crates/slicer-ir/src/resolved_config.rs`) is a **fifth** key with `omit_from_config_block: true`.
   - `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` still appends 8 historical alias names to `expected` (matching pre-rename names) even though `ORCA_CONFIG_ALIAS_KEYS` (`crates/slicer-gcode/src/serialize.rs`) now has only 3 rows (`resolution`, `support_material`, `spiral_mode`).
   - Audit whether any enum key added since `f0d46bb4` needs a `translate_appendix_enum` arm.

---

## 6. Open ticket [140](./140-e2e-pressure-advance-vector-ingest-regression.md) — Status of the 5 e2e reds & residual contract

### Code verification

1. **Commit `44e10bcb`** (`fix(wayfinder): tickets 140/47 — vector-tolerant ingest for 4 per-filament scalar-subset keys`) already changed all four offending `ResolvedConfig` fields (`crates/slicer-ir/src/resolved_config.rs`) to vector-tolerant extractors:
   - `enable_pressure_advance` → `extract_bool_or_first`
   - `pressure_advance` → `extract_float_or_first`
   - `filament_flush_temp` → `extract_u32_or_first`
   - `filament_flush_volumetric_speed` → `extract_float_or_first`
2. **Every overlapping list key in `resources/cube_4color.3mf` is now vector-tolerant at BOTH ingestion and resolution:**
   - Cross-checking all 197 JSON-array keys in `resources/cube_4color.3mf` (`Metadata/project_settings.config`) against all 72 `cli`/`cli_opt` rows of `declare_resolved_config!` (`crates/slicer-ir/src/resolved_config.rs`) yields 17 overlapping keys (`filament_diameter`, `printable_area`, `enable_pressure_advance`, `pressure_advance`, `filament_flush_temp`, `filament_flush_volumetric_speed`, the 10 `machine_max_*` pairs, `filament_density`), and **17/17** use a vector-tolerant extractor (`extract_*_or_first`, `extract_machine_limit_pair`, `extract_float_list`).
   - Additionally, `ConfigIngestor::tolerant` (`crates/slicer-config/src/ingestion.rs`, called by `load_live_modules_for_plan_manifest_first`) routes **every** scalar-declared registry key authored as a `List` through `coerce_scalar_list` (which takes element 0's typed scalar and records `IngestionWarning::UntypedValue`), and `validate_extension` (`crates/slicer-config/src/resolution.rs`) + `ConfigView`'s `envelope` (`crates/slicer-ir/src/slice_ir.rs`) unwrap first-element envelopes consistently.
3. **Status of the 5 named e2e tests from ticket 140:**
   - **2 retired/merged** in commit `1d40113f` (`test(e2e): audit false-green claims and share duplicate slices (t114)`): `paint_config_override_visibly_differs_gcode` and `modifier_infill_boundary_anchoring` no longer exist in `crates/slicer-runtime/tests/`.
   - **3 surviving tests:**
     - `cube_painted_e2e_tdd::painted_cube_3mf_reaches_paint_segmentation` (`crates/slicer-runtime/tests/e2e/cube_painted_e2e_tdd.rs`)
     - `modifier_infill_tdd::modifier_infill_two_densities` (`crates/slicer-runtime/tests/e2e/modifier_infill_tdd.rs`)
     - `modifier_support_territory_e2e_tdd::modifier_support_territory_top_shell_layers_keep_full_walls_and_internal_bridge_role` (`crates/slicer-runtime/tests/e2e/modifier_support_territory_e2e_tdd.rs`)
   - **Live verification (`8821b30f`, guests fresh via `cargo xtask build-guests --check` exit `0`):**
     ```
     cargo test -p slicer-runtime --test e2e -- \
       "painted_cube_3mf_reaches_paint_segmentation" \
       "modifier_infill_two_densities" \
       "modifier_support_territory_top_shell_layers_keep_full_walls_and_internal_bridge_role"
     # test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 175 filtered out; finished in 92.95s
     ```

### Residual contract for [ticket 125](./125-rule-per-tool-config-model.md)

The e2e crash regression itself is **resolved** (ticket 140 can be closed in its own session once verified). What remains for ticket 125 is **multi-element vector fidelity**:
- Today `coerce_scalar_list` + `extract_*_or_first` take index `0` and discard elements `1..N` (emitting `IngestionWarning::UntypedValue`), so a multi-filament 3MF with distinct per-filament `pressure_advance`, `enable_pressure_advance`, `filament_diameter`, `filament_flush_temp`, `filament_flush_volumetric_speed`, `nozzle_diameter`, `filament_max_volumetric_speed`, etc. applies filament 0's value to every tool unless `tool_config:<n>:<key>` is supplied explicitly.
- Strict `ConfigIngestor::new` (used in `merge_model_scopes` for per-object/modifier deltas) still rejects a `List` on a scalar-declared key; keep that distinction in mind if per-object metadata ever carries Orca list spellings.

---

## 7. Authoritative schema-registration contract for future packets (Phase 2 checklist)

Every future packet (and direct-implementation ticket) that adds or modifies a config key must satisfy this checklist, verified against `crates/slicer-config/src/{lib,ingestion,resolution}.rs`, `crates/slicer-ir/src/{resolved_config,feedrate,config_schema,slice_ir}.rs`, `crates/slicer-scheduler/src/{manifest,execution_plan}.rs`, and `docs/03_wit_and_manifest.md`:

### A. Choose the declaration channel (one authoritative home; `ConfigSchemaRegistry` joins all four)

1. **Module-owned key** (consumed only by one or more WASM/native modules, or read from `ResolvedConfig.extensions`):
   - Declare in the owning module manifest(s) under `[config.schema.<key>]` (`modules/core-modules/<mod>/<mod>.toml`).
   - Supported `type` values (`slicer_schema::VALID_CONFIG_TYPES`): `bool`, `int`, `float`, `string`, `enum`, `int-list`, `float-list`, `string-list`, `percent`, `float_or_percent`.
   - **Reconciliation rules (`assemble_registry`, `crates/slicer-config/src/lib.rs`, ADR-0067):**
     - `type` MUST match across all declarers (host + modules), else fatal `RegistryLoadError::TypeDisagreement`.
     - For `type = "enum"`, `values` MUST match exactly across all declarers, else fatal `RegistryLoadError::EnumDomainDisagreement`.
     - Numeric `[min, max]` bounds intersect across declarers (emits `RegistryWarning::BoundsIntersection` when >1 declarer sets bounds).
     - `default`: host always wins over modules (module defaults on host-owned keys emit `RegistryWarning::ModuleDefaultForHostKey`); among modules only, alphabetically-first `module_id` wins (emits `RegistryWarning::ClaimExclusiveDivergence` if claim-exclusive modules disagree).
     - Always supply a `default` unless absence is semantically meaningful (otherwise `seed_registry_defaults` cannot materialize the key and a `require_*` read will fail).
   - **Every module that reads `<key>` MUST declare `<key>` in its own manifest** (`project_declared_config_view` → `ConfigView::from_declared` whitelists per module; enforced by `guest_config_reads_are_declared` in `crates/slicer-runtime/tests/contract/resolved_config_view_tdd.rs`).
   - **Use fail-closed `ConfigView::require_*` reads in core modules** — no `.unwrap_or(<literal>)` fallback chains (enforced by `guest_config_literal_fallback_census_is_zero`).
2. **Host `ResolvedConfig` field** (`declare_resolved_config!` in `crates/slicer-ir/src/resolved_config.rs`):
   - **Postcard layout warning:** `ResolvedConfig` is serialized positionally in `RegionMapIR` (frozen 3.0.0 decode test in `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`). Adding or removing a struct field breaks wire compatibility unless the IR schema version is bumped with a migration! Prefer **`HOST_RUNTIME_KEYS` + `ResolvedConfig.extensions` accessor** (the `resolution` and `filament_max_volumetric_speed` precedent in `crates/slicer-ir/src/resolved_config.rs`) unless a fixed typed field is genuinely required.
   - Update `PartialEq`, `Hash`, `host_key_denied_scopes`, and `docs/config/host-keys.toml` + `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` (+ `cargo xtask gen-config-docs`).
   - Never add a key to `ResolvedConfig` without checking whether OrcaSlicer serializes it as a `coFloats`/`coInts`/`coBools` array in `project_settings.config` (use `extract_*_or_first` or list extractor when applicable).
3. **Host speed key** (`crates/slicer-ir/src/feedrate.rs`):
   - Update all four lockstep tables (`FeedrateConfig`, `SPEED_KEYS`, `SPEED_META`, `SPEED_BOUNDS`, `SPEED_DENIED_SCOPES` — compile-time length assertions enforce alignment), plus `docs/config/host-keys.toml` `[speeds]` and `host_keys_doc_lock_tdd::speeds_match_feedrate_default` (exhaustive destructuring).
   - If the speed accepts percent spellings over another speed, set `wire_type: Some("float_or_percent")` in `SPEED_META`, declare `base_key` on any module manifest that also declares it (or handle `ResolvedFloatOrPercent` in `FeedrateConfig` like `internal_bridge_speed`), and note that `SPEED_DENIED_SCOPES` defaults to `WHOLE_PRINT_ONLY_SCOPES`.
4. **Host runtime / export / selector key** (`HOST_RUNTIME_KEYS` in `crates/slicer-ir/src/resolved_config.rs`):
   - Required for any host-read key that does not live in `declare_resolved_config!`, `SPEED_KEYS`, or a module manifest — otherwise `ConfigIngestor` warn-drops it as `IngestionWarning::UnrecognizedKey` and it never reaches `ScopedConfig` or `ResolvedConfig.extensions`!
   - Mirror in `docs/config/host-keys.toml` (`[host_runtime]` or `[resolved_config]`) + `host_keys_doc_lock_tdd.rs` when it carries a host-owned default.

### B. Required policy fields on every new/modified key

1. **`denied_scopes` (ADR-0069 — permissive by default, union across declarers):**
   - Valid vocabulary (`ALLOWED_DENIED_SCOPES` in `crates/slicer-config/src/lib.rs`): `"global"`, `"object"`, `"layer_range"`, `"modifier"`, `"paint_semantic"`, `"tool"`. Any other string is fatal `RegistryLoadError::UnknownDeniedScope`.
   - Empty `denied_scopes` means statable at **every** scope. **Do not leave `denied_scopes` empty on a machine/emitter/print-wide key**: author `WHOLE_PRINT_ONLY_SCOPES` (`["object", "layer_range", "modifier", "paint_semantic", "tool"]`) or `TOOL_CAPABLE_SCOPES` (`["object", "layer_range", "modifier", "paint_semantic"]`) on **every** declarer (host AND module manifests — pinned by `crates/slicer-config/tests/scope_eligibility_tdd.rs`).
   - Across multiple declarers, `assemble_registry` takes the **union** of `denied_scopes`.
2. **`selector` (ADR-0067):**
   - Set `selector = true` only on load-time claim/dispatch selectors (e.g. `wall_generator`).
   - A `selector = true` key MUST deny all 5 per-region scopes (`object`, `layer_range`, `modifier`, `paint_semantic`, `tool`), else fatal `RegistryLoadError::SelectorStatablePerRegion`.
   - Selector keys are never seeded by `seed_registry_defaults`; their global authored values are exposed on `IngestionOutcome::selector_values`.
3. **`base_key` (ADR-0067 / ADR-0068 Phase B):**
   - For any `percent` or `float_or_percent` key whose base is another config key (canonical `ratio_over`), set `base_key = "<base_key>"`.
   - `validate_base_keys` (`crates/slicer-config/src/lib.rs`) enforces at load time that `base_key` exists (`BaseKeyMissing`), has `field_type` `"float"` or `"float_or_percent"` (`BaseKeyNotPercentCompatible`), and forms no cycle (`BaseKeyCycle`).
   - Phase B (`expand_automatic_values`, `crates/slicer-config/src/lib.rs`) expands `Percent` / `FloatOrPercent { is_percent: true }` against `base_key` (consulting `ExpansionContext::tool_bases` first when `tool_index` is `Some`), producing an absolute value before `ConfigView` binding.
   - Use `type = "percent"` (NOT `float_or_percent`) for pure-percentage keys (canonical `coPercent`), so bare JSON numbers coerce to `Percent` at ingestion.
4. **`config_block` (`omit_from_config_block`):**
   - Default `true` (emitted into G-code `CONFIG_BLOCK` via `ConfigSchemaRegistry::config_block_map`).
   - Set `config_block = false` (manifest) or `omit_from_config_block: true` (`HostKeyMeta`) only for invocation-only or intentionally omitted keys (any-false-wins across declarers).
   - If the key's PnP enum spelling differs from OrcaSlicer's wire literal, add a translation arm in `translate_appendix_enum` (`crates/slicer-gcode/src/serialize.rs`).
5. **Legacy aliases (`CONFIG_KEY_ALIASES`, `crates/slicer-config/src/ingestion.rs`):**
   - Only add an entry when a legacy key spelling must remain accepted; supplying both legacy and canonical in one scope is rejected (`reject_alias_conflicts` / `apply_delta`).
   - Under this map's standardisation policy, prefer canonical OrcaSlicer names with no alias unless backward compatibility requires one.
6. **Modifiers (`ModifierKind`, ADR-0070) and Layer Ranges (`LayerConfigRange`, ADR-0068):**
   - Never encode modifier routing inside `config_delta.fields["subtype"]`; use typed `ModifierVolume.kind` (`ModifierKind::{ParameterModifier, NegativePart, SupportEnforcer, SupportBlocker}` in `crates/slicer-ir/src/slice_ir.rs`). Modifier deltas are ingested strictly through `ConfigIngestor::new` (`merge_model_scopes` in `crates/slicer-runtime/src/run.rs`) and checked against `denied_scopes` and `[min, max]` (`validate_modifier_deltas`).
   - Layer-range overrides are authored via `LayerRangeInput` → `ConfigIngestor::ingest_layer_ranges` → `ScopedConfig.layer_ranges` (`crates/slicer-config/src/ingestion.rs`), evaluated on half-open world-Z `[min_z, max_z)` against layer top Z by `LayerConfigRange::covers`, sitting between `Object` and `Modifier` in `resolve_scope_stack`. `layer_height` feeds `query_layer_height_profile` / `query_z_grid` (`crates/slicer-config/src/resolution.rs`); overlapping ranges stating unequal values for any other key fail loudly with `LayerRangeLoadError::ConflictingOverlap`.
7. **Contract tests every config-touching packet should run:**
   - `cargo test -p slicer-config` (`registry_assembly_tdd`, `registry_census_tdd`, `scope_eligibility_tdd`, `scope_resolution_tdd`, `typed_scope_ingestion_tdd`, `automatic_value_expansion_tdd`, `resolved_config_view_tdd`, `layer_range_scope_tdd`, `resolver_validation_tdd`)
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock`
   - `cargo test -p slicer-runtime --test contract -- resolved_config_view`
   - `cargo test -p slicer-runtime --test e2e -- resolved_config_view_no_drop`
   - `cargo xtask gen-config-docs` (when touching `docs/config/host-keys.toml` or module manifests) and `cargo xtask build-guests` (when touching any core module's Rust/TOML).
