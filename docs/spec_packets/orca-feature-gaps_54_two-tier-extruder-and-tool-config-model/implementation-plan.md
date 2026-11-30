# Implementation Plan: orca-feature-gaps_54_two-tier-extruder-and-tool-config-model

Every step leaves the workspace compiling. Steps 1–3 build the additive two-tier schema, scope, explosion, topology, and unpainted-region machinery first so Step 4's breaking `filament_density` / `RegionMapIR` migration switches every consumer directly onto `tool_configs` and host-computed `tool_count` with zero temporary shims. After any edit to `crates/slicer-schema/wit/**`, `crates/slicer-{ir,macros,sdk,core}/**`, or `modules/core-modules/**`, run `cargo xtask build-guests --check` (judge by exit code: 0 fresh, 1 stale, 3 infra error) and rebuild guests before interpreting guest or e2e test results.

## Step 0: Preflight facts

- Objective: confirm every pre-existing symbol, test aggregator, and fallout site against the current working tree before editing.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs`: confirm `CURRENT_REGION_MAP_IR_SCHEMA_VERSION`, `RegionMapIR`, `ConfigView` (`require_*`, `envelope`).
  - `crates/slicer-ir/src/resolved_config.rs`: confirm `HostConfigKey`, `HostRuntimeKey`, `HOST_RUNTIME_KEYS`, `TOOL_CAPABLE_SCOPES`, `WHOLE_PRINT_ONLY_SCOPES`, `host_key_denied_scopes`, `filament_density`, `filament_density_for`.
  - `crates/slicer-config/src/{lib,ingestion,resolution}.rs`: confirm `ALLOWED_DENIED_SCOPES`, `PER_REGION_SCOPES`, `RegistryEntry`, `ExpansionContext`, `ExpansionResolver`, `ConfigScope`, `ScopedConfig`, `ConfigIngestor`, `decode_wire_key`, `coerce_scalar_list`, `ResolutionTarget`, `resolve_scope_stack`.
  - `crates/slicer-core/src/algos/region_mapping.rs`: confirm `execute_region_mapping_inner`, `resolved_target_config_for_layer`, `stamp_pre_resolved_sub_region_configs`.
  - `crates/slicer-wasm-host/src/host.rs`, `crates/slicer-macros/src/lib.rs`, `crates/slicer-sdk/src/host.rs`: confirm `HostExecutionContext`, `derive_tool_count`, `HostConfigView`, `__slicer_adapt_config`, `__sdk_host_services_import`.
  - `crates/slicer-gcode/src/emit.rs` & `m73.rs`: confirm `emit_from_reconciled_layers` (`filament_area`, `tool_diameters`, `self.resolved_config.filament_density`).
- Verify: `rg -n 'CURRENT_REGION_MAP_IR_SCHEMA_VERSION|ALLOWED_DENIED_SCOPES|derive_tool_count|__slicer_adapt_config' crates/slicer-ir/src crates/slicer-config/src crates/slicer-wasm-host/src crates/slicer-macros/src`
- Done when: every cited symbol resolves at its crate-qualified path.

## Step 1: `VectorScope` metadata, `"extruder"` scope eligibility, `nozzle_diameter` promotion, and `filament_map` declaration

- Objective: establish the schema-level metadata (`VectorScope`), `"extruder"` scope deny-list vocabulary, host authority for `nozzle_diameter`, and host declaration for `filament_map`, with zero behaviour regressions on existing configs.
- Surface:
  - `crates/slicer-ir/src/config_schema.rs`: add `VectorScope` enum and `#[serde(default)] pub vector_scope: VectorScope` on `ConfigFieldEntry`.
  - `crates/slicer-ir/src/resolved_config.rs`:
    - Add `pub vector_scope: VectorScope` on `HostConfigKey` and `HostRuntimeKey` (defaulting to `VectorScope::None` in `declare_resolved_config!` unless annotated, or via a `host_key_vector_scope(key: &str) -> VectorScope` table matching `host_key_denied_scopes`).
    - Add `"extruder"` to `WHOLE_PRINT_ONLY_SCOPES`; define `pub const EXTRUDER_CAPABLE_SCOPES: &[&str] = &["object", "layer_range", "modifier", "paint_semantic"];` (keeping `extruder` and `tool` statable under `Extruder(e) < Tool(f)`).
    - Tag existing live keys: `VectorScope::Tool` for `filament_diameter`, `filament_density`, `filament_max_volumetric_speed`, `filament_flush_temp`, `filament_flush_volumetric_speed`, `nozzle_temperature_range_high`; `VectorScope::Extruder` for `nozzle_diameter`, `retract_length`, `enable_pressure_advance`, `pressure_advance`; keep all 10 `machine_max_*` pairs at `VectorScope::None`.
    - Add `nozzle_diameter` to `HOST_RUNTIME_KEYS` (`field_type: "float"`, `scope: SCOPE_PRINTER`, `default: Some("0.4")`, `min: Some(0.01)`, `max: Some(2.0)`, `denied_scopes: EXTRUDER_CAPABLE_SCOPES`, `vector_scope: VectorScope::Extruder`).
    - Add `filament_map` to `HOST_RUNTIME_KEYS` (`field_type: "int-list"`, `scope: SCOPE_PRINTER`, `default: None`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`).
  - `crates/slicer-scheduler/src/manifest.rs`: parse optional `vector_scope = "none" | "tool" | "extruder"` in `parse_config_field_entry` (fatal manifest parse error on unknown value or non-string; reject `vector_scope != "none"` on `*-list` field types).
  - `crates/slicer-config/src/lib.rs`:
    - Add `"extruder"` to `ALLOWED_DENIED_SCOPES` and `PER_REGION_SCOPES`.
    - Add `pub vector_scope: VectorScope` on `RegistryEntry` and `RegistryLoadError::VectorScopeDisagreement { key, first_provenance, first, second_provenance, second }`.
    - Reconcile `vector_scope` in `assemble_registry`: explicit non-`None` declarations must agree across all declarers; a host declaration's `vector_scope` is reconciled against any module declaration that explicitly states a conflicting `vector_scope` (disagreement is fatal `VectorScopeDisagreement`).
  - `modules/core-modules/{classic-perimeters,arachne-perimeters,machine-gcode-emit,traditional-support,tree-support,tree-support-planner,wave-overhangs}/*.toml`: annotate `[config.schema.nozzle_diameter]` with `vector_scope = "extruder"` (and drop or retain `default = 0.4` consistent with ADR-0067's `ModuleDefaultForHostKey` warning policy; check `manifest_default_reconcile_tdd.rs` for any warning-count assertion).
- New contract:
  - `crates/slicer-ir/src/config_schema.rs`:
    ```rust
    #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
    #[serde(rename_all = "snake_case")]
    pub enum VectorScope { #[default] None, Tool, Extruder }
    ```
  - `crates/slicer-config/src/lib.rs`: `RegistryEntry.vector_scope: VectorScope`, `RegistryLoadError::VectorScopeDisagreement`.
- Fallout:
  - Struct-literal sites for `ConfigFieldEntry`, `HostConfigKey`, `HostRuntimeKey`, and `RegistryEntry` (`cargo xtask check-literals` enforces FRU in tests).
  - `crates/slicer-config/tests/scope_eligibility_tdd.rs` (`AC1_WHOLE_PRINT_ONLY`, `AC1_TOOL_CAPABLE`, `assert_host_denial_roster_is_exact`, `scope_pairs`): update expected `"extruder"` membership in `WHOLE_PRINT_ONLY_SCOPES`, add `nozzle_diameter` and `filament_map` host-channel roster expectations.
  - `crates/slicer-config/tests/registry_assembly_tdd.rs` and `crates/slicer-config/tests/registry_census_tdd.rs`: add `vector_scope_disagreement_is_fatal` and update host key counts/roster if pinned.
  - `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` and `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs`: check registry-derived key expectations for `filament_map` and `ModuleDefaultForHostKey` warnings on `nozzle_diameter`.
- Verify: `cargo test -p slicer-config --test registry_assembly_tdd --test scope_eligibility_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-scheduler --test scheduler_contract -- module_manifest_tdd 2>&1 | tee target/test-output.log`
- Done when: `VectorScope` reconciles cleanly across host and module channels, disagreement fails with `VectorScopeDisagreement`, and `nozzle_diameter` + `filament_map` appear in `HostChannels::from_live()`.

## Step 2: `ConfigScope::Extruder(u32)`, Orca array explosion, `filament_map` resolution, and two-pass `ExpansionContext::extruder_bases`

- Objective: implement the complete two-tier scope engine, Orca vector ingestion, topology count derivation, and extruder-aware automatic expansion inside `slicer-config`.
- Surface:
  - `crates/slicer-config/src/ingestion.rs`:
    - Add `ConfigScope::Extruder(u32)` variant placed **between** `PaintSemantic(String)` and `Tool(u32)` so `Ord` matches `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`.
    - Add `extruder_config:<u32>:<key>` parsing in `decode_wire_key` (mirroring `tool_config:<u32>:<key>`, returning fatal `ConfigIngestionError::MalformedScopeKey` on non-numeric index or wrong arity).
    - Track observed vector lengths on `ScopedConfig`: `pub observed_tool_vector_len: usize`, `pub observed_extruder_vector_len: usize`.
    - In `ConfigIngestor::tolerant`: when ingesting a flat `Global`-scoped entry whose registry entry is scalar-typed and has `vector_scope == Tool | Extruder` and value is `ConfigValue::List(items)`:
      - If `items.is_empty()`: record `IngestionWarning::UntypedValue` and skip inserting.
      - Otherwise update `observed_*_vector_len`, coerce each element against `entry.field_type`, write element `0` to `ConfigScope::Global` (without overwriting an explicitly authored `Global` scalar) and elements `1..N` to `ConfigScope::Tool(i)` / `ConfigScope::Extruder(i)` (without overwriting explicitly authored `tool_config:i:<key>` / `extruder_config:i:<key>`). Ensure explicit scoped keys always beat exploded array elements regardless of HashMap iteration order (track explicit vs exploded provenance inside `ConfigIngestor` before `finish()`).
    - Keep `ConfigIngestor::new` (strict mode, used for object/modifier deltas) rejecting `ConfigValue::List` on scalar keys with `ConfigIngestionError::TypeMismatch`.
  - `crates/slicer-config/src/lib.rs`:
    - Update `scope_denial_label` to map `ConfigScope::Extruder(_) => "extruder"`.
    - Add `pub extruder_bases: BTreeMap<u32, BTreeMap<String, f64>>` to `ExpansionContext`, and `extruder_index: Option<u32>` to `ExpansionResolver` (`required_base` checks `tool_bases[t]` → `extruder_bases[e]` → `source` → `nozzle_diameter_mm`).
  - `crates/slicer-config/src/resolution.rs`:
    - Add `pub extruder_index: Option<u32>` to `ResolutionTarget` and include it in `resolved_target_key` (or derive `extruder_index` deterministically when `tool_index` is resolved via `ToolTopology`).
    - Add `pub struct ToolTopology { pub tool_count: u32, pub extruder_count: u32, pub filament_map: Vec<u32> }` with `pub fn extruder_for_tool(&self, tool_index: u32) -> Option<u32>` and `pub fn resolve_tool_topology(scoped: &ScopedConfig, referenced_tools: &[u32]) -> Result<ToolTopology, ResolutionError>`.
    - Add `ResolutionError::InvalidFilamentMap { index: usize, value: i64, extruder_count: u32 }` and `ResolutionError::UnmappedMultiExtruderTools { tool_count: u32, extruder_count: u32 }`.
    - Update `resolve_scope_stack` to apply `ConfigScope::Extruder(e)` immediately after `PaintSemantic` and before `ConfigScope::Tool(f)`, passing both `extruder_index` and `tool_index` to `expand_automatic_values`.
- New contract:
  - `crates/slicer-config/src/ingestion.rs`: `ConfigScope::Extruder(u32)`, `ScopedConfig::{observed_tool_vector_len, observed_extruder_vector_len}`.
  - `crates/slicer-config/src/resolution.rs`: `ToolTopology`, `resolve_tool_topology`, `ResolutionError::{InvalidFilamentMap, UnmappedMultiExtruderTools}`.
  - `crates/slicer-config/src/lib.rs`: `ExpansionContext.extruder_bases`.
- Fallout:
  - Exhaustive matches on `ConfigScope` and `ResolutionError` across `slicer-config`, `slicer-scheduler`, `slicer-core`, and `slicer-runtime`.
  - Struct-literal sites for `ResolutionTarget`, `ExpansionContext`, and `ScopedConfig` in `slicer-config` and `slicer-runtime` tests.
  - Add unit tests in `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (AC-2, AC-N2, AC-N3) and `crates/slicer-config/tests/scope_resolution_tdd.rs` (AC-1, AC-3, AC-N4).
- Verify: `cargo test -p slicer-config 2>&1 | tee target/test-output.log`
- Done when: all `slicer-config` tests pass, proving precedence, `arr[0] → Global` preservation of tool-0 object/modifier overrides, explicit-prefix dominance, empty-array warning, and `filament_map` validation/fallback.

## Step 3: Unpainted-region tool identity, runtime two-tier scope resolution, and retiring raw `nozzle_diameter` reads

- Objective: unify unpainted-region tool identity in `execute_region_mapping_inner`, resolve `ToolTopology` and both extruder + tool configs in `resolve_runtime_scopes`, and remove raw `config_source` reads of `nozzle_diameter` and `filament_density` in `slicer-runtime`.
- Surface:
  - `crates/slicer-core/src/algos/region_mapping.rs`:
    - Extract a shared helper `resolve_region_tool_index(chain: &[(String, PaintValue)], object_config: &BTreeMap<String, ConfigValue>, modifiers: &[ModifierVolume]) -> Option<u32>` (matching `LayerSelection` / `layer_executor`: `("material", PaintValue::ToolIndex(n))` paint chain → highest-priority modifier `extruder` → object `extruder` → `None` / `0` fallback when needed).
    - Pass the resolved `tool_index` (and derived `extruder_index` via `ToolTopology` on `RegionResolutionAuthority`) to `resolved_target_config_for_layer` for both base regions and modifier sub-regions in `execute_region_mapping_inner`.
    - Add `unpainted_extruder_resolves_tool_scope` to `crates/slicer-core/tests/algo_region_mapping_tdd.rs`.
  - `crates/slicer-runtime/src/run.rs`:
    - Collect object- and modifier-referenced `extruder` tool indices into `referenced_tools` alongside `configured_tools` and `painted_tools`.
    - Call `resolve_tool_topology(&scoped, &referenced_tools)` once inside `resolve_runtime_scopes` and store `pub topology: ToolTopology`, `pub extruder_configs: BTreeMap<u32, ResolvedConfig>`, and `pub tool_configs: BTreeMap<u32, ResolvedConfig>` (resolved over `0..topology.tool_count` and `0..topology.extruder_count`) on `RuntimeResolvedScopes`.
    - Extend `build_expansion_context` to populate both `extruder_bases` (from Pass-1 `preliminary_extruders`) and `tool_bases` (from Pass-1 `preliminary_tools`), so Pass-2 expands `base_key = "nozzle_diameter"` per extruder and per tool.
    - Replace `parse_support_tool_selection`'s `config_source.get("filament_density")` length check with `topology.tool_count`.
    - Retire `run_slice_shared`'s raw `config_source.get("nozzle_diameter")` read; read `expansion_context.nozzle_diameter_mm` (or `default_resolved_config.extensions["nozzle_diameter"]`).
  - `crates/slicer-runtime/src/builtins/region_mapping_producer.rs`: pass `topology` through `RegionResolutionAuthority`.
- Fallout:
  - Struct-literal sites for `RegionResolutionAuthority` and `RuntimeResolvedScopes`.
  - Verify `crates/slicer-runtime/tests/integration/automatic_value_expansion_tdd.rs` and add a two-extruder `nozzle_diameter = ["0.4", "0.6"]` expansion test (AC-4).
- Verify: `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd 2>&1 | tee target/test-output.log` and `cargo test -p slicer-runtime --test integration -- automatic_value_expansion_tdd region_mapping_tdd 2>&1 | tee target/test-output.log`
- Done when: unpainted objects with `extruder = 1` receive `Extruder(e)` + `Tool(1)` resolved geometry config, `nozzle_diameter = ["0.4", "0.6"]` drives distinct expanded line widths per extruder, and zero raw `config_source.get("nozzle_diameter")` reads remain in `run_slice_shared`.

## Step 4: Migrate `ResolvedConfig::filament_density` to `Option<f64>`, bump `RegionMapIR` major version, fix per-tool E-axis `filament_diameter`, and update `CONFIG_BLOCK`

- Objective: remove the last one-off per-tool `Vec<f64>` field on `ResolvedConfig`, bump `RegionMapIR` cleanly, wire per-tool `filament_diameter` into E-axis extrusion math, and preserve comma-separated `CONFIG_BLOCK` output for multi-tool/multi-extruder `vector_scope` keys.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs`:
    - Change `filament_density` in `declare_resolved_config!` from `cli @filament "filament_density" filament_density: Vec<f64> = Vec::new() => extract_float_list;` to `cli_opt @filament "filament_density" filament_density: Option<f64> = None => extract_float;`.
    - Update `PartialEq`, `Hash`, `to_config_map` (emit `ConfigValue::Float(d)` when `Some(d)`, omit when `None`), and retire `ResolvedConfig::filament_density_for`.
  - `crates/slicer-ir/src/slice_ir.rs`: bump `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` from `3.0.0` to `4.0.0` with a doc comment recording the `filament_density: Vec<f64> → Option<f64>` breaking layout change.
  - `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`: keep `FROZEN_FIXTURE_BYTES` and `FROZEN_EXPECTED_JSON` untouched; keep `LegacyResolvedConfig.filament_density: Vec<f64>` and lift `legacy.filament_density.first().copied()` in `From<LegacyResolvedConfig> for ResolvedConfig`; update version assertions so the frozen `3.0.0` fixture lifts to `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` and add a round-trip check for `Some(1.27)` / `None` scalar `filament_density`.
  - `crates/slicer-gcode/src/emit.rs` & `crates/slicer-gcode/src/m73.rs`:
    - Collect per-tool densities (`BTreeMap<u32, f64>` or dense `Vec<f64>` built from `self.tool_configs` + `self.resolved_config.filament_density`) when invoking `m73` / estimator.
    - In `DefaultGCodeEmitter::emit_from_reconciled_layers`, compute `filament_area` per active tool from `self.tool_configs.get(&active_tool).map(|c| c.filament_diameter).unwrap_or(self.resolved_config.filament_diameter)` instead of computing it once globally.
  - `crates/slicer-runtime/src/run.rs`: update `run_slice_shared`'s `weight_grams` calculation to read per-tool density from `resolved_scopes.tool_configs` (falling back to `default_resolved_config.filament_density`), returning `None` when no tool or global density is configured.
  - `crates/slicer-config/src/lib.rs`: add `config_block_map_with_scopes(&self, default: &ResolvedConfig, extruders: &BTreeMap<u32, ResolvedConfig>, tools: &BTreeMap<u32, ResolvedConfig>, topology: &ToolTopology) -> BTreeMap<String, ConfigValue>` (used by `run_pipeline_fork` in `crates/slicer-runtime/src/run.rs`) to emit `ConfigValue::List` for `VectorScope::Tool` keys when `topology.tool_count > 1` and `VectorScope::Extruder` keys when `topology.extruder_count > 1`.
  - `crates/slicer-wasm-host/src/host.rs`: temporarily keep `derive_tool_count` compiling against `ConfigValueStorage::Float` until Step 5 replaces it with host-computed `topology.tool_count`.
- New contract:
  - `crates/slicer-ir/src/resolved_config.rs`: `ResolvedConfig.filament_density: Option<f64>`.
  - `crates/slicer-ir/src/slice_ir.rs`: `CURRENT_REGION_MAP_IR_SCHEMA_VERSION = SemVer { major: 4, minor: 0, patch: 0 }`.
- Fallout:
  - Every `filament_density: vec![...]` literal in `crates/slicer-ir/src/resolved_config.rs` unit tests, `crates/slicer-wasm-host/tests/contract/authored_coloring_grant_and_strip_tdd.rs`, `crates/slicer-gcode/tests/m73.rs`, and `crates/slicer-runtime/tests/`.
  - Add `per_tool_filament_diameter_drives_e_axis` in `crates/slicer-gcode/tests/gcode_emit_tdd.rs` (AC-7) and multi-tool `CONFIG_BLOCK` test in `crates/slicer-runtime/tests/integration/gcode_header_thumbnail_config_blocks_tdd.rs` (AC-10).
- Verify: `cargo test -p slicer-ir --lib --test region_map_versioned_decode_tdd 2>&1 | tee target/test-output.log`, `cargo test -p slicer-gcode --test gcode_emit_tdd --test m73 2>&1 | tee target/test-output.log`, and `cargo test -p slicer-runtime --test integration -- gcode_header_thumbnail_config_blocks_tdd progress_events_tdd 2>&1 | tee target/test-output.log`
- Done when: `RegionMapIR` decode tests, E-axis per-tool diameter test, `progress_events_tdd` (`gcode_weight_grams` absent when unconfigured), and `CONFIG_BLOCK` multi-tool rendering all pass.

## Step 5: `ConfigView` list/child-view API, WIT widening, host/macro/SDK parity, and `machine-gcode-emit` alignment

- Objective: expose host-computed `tool-count()`, `extruder-count()`, `extruder-for-tool()`, typed list getters, and schema-whitelisted `for-tool()` / `for-extruder()` views uniformly across WIT guests and native integrated modules, and close `DEV-168` clause (c) in `machine-gcode-emit`.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs`: extend `ConfigView` with:
    - Private `tool_views: BTreeMap<u32, ConfigView>` and `extruder_views: BTreeMap<u32, ConfigView>` (default empty; preserved by `Clone`/`PartialEq`).
    - `with_scoped_views(self, tool_views: BTreeMap<u32, ConfigView>, extruder_views: BTreeMap<u32, ConfigView>) -> Self`, `for_tool(&self, tool_index: u32) -> Option<&ConfigView>`, `for_extruder(&self, extruder_index: u32) -> Option<&ConfigView>`.
    - `get_float_list(&self, key: &str) -> Option<Vec<f64>>`, `get_string_list(&self, key: &str) -> Option<Vec<String>>`, `require_float_list(&self, key: &str) -> Result<Vec<f64>, ConfigReadError>`, `require_string_list(&self, key: &str) -> Result<Vec<String>, ConfigReadError>`.
  - `crates/slicer-schema/wit/deps/config.wit`: widen `resource config-view`:
    - `get-float-list: func(key: string) -> option<list<f64>>;`
    - `get-string-list: func(key: string) -> option<list<string>>;`
    - `for-tool: func(tool-index: u32) -> option<config-view>;`
    - `for-extruder: func(extruder-index: u32) -> option<config-view>;`
  - `crates/slicer-schema/wit/deps/common.wit`: widen `interface host-services`:
    - `extruder-count: func() -> u32;`
    - `extruder-for-tool: func(tool-index: u32) -> option<u32>;`
  - `crates/slicer-wasm-host/src/{host,dispatch,selection,marshal/native}.rs`:
    - Store `tool_count: u32`, `extruder_count: u32`, `filament_map: Vec<u32>`, and per-tool / per-extruder `ConfigViewData` (each projected through `project_declared_config_view` using the calling module's own manifest whitelist) on `HostExecutionContext` and `ConfigViewData` (using a `ResourceTable` child allocation in `HostConfigView::for_tool` / `for_extruder`; child views return `None` for nested `for_tool`/`for_extruder` to prevent recursion).
    - Replace `derive_tool_count` in `HostExecutionContext::tool_count` and `build_dispatch_authored_coloring_context` with the host-computed `topology.tool_count`.
    - Implement `HostConfigView::{get_float_list, get_string_list, for_tool, for_extruder}` and `hs::Host::{tool_count, extruder_count, extruder_for_tool}`.
    - On the native dispatch leg (`dispatch.rs` + `marshal/native.rs` + `selection.rs`), populate `ConfigView::with_scoped_views(...)` with the exact same whitelisted child views and install `slicer_sdk::host::with_tool_topology(...)` around every native module invocation.
  - `crates/slicer-macros/src/lib.rs`: update `__slicer_adapt_config` so root config adaptation hydrates `tool_views` (for `0..tool_count()`) and `extruder_views` (for `0..extruder_count()`) via `wit_cfg.for_tool(t)` / `wit_cfg.for_extruder(e)` using a non-recursive helper `__slicer_adapt_config_flat`.
  - `crates/slicer-sdk/src/host.rs`: add `extruder-count` and `extruder-for-tool` to `__sdk_host_services_import` on `wasm32`; add thread-local `ToolTopologyScope` (`pub struct ToolTopology`, `pub fn with_tool_topology<R>(...) -> R`) on `not(wasm32)`; implement `pub fn tool_count() -> u32`, `pub fn extruder_count() -> u32`, and `pub fn extruder_for_tool(tool_index: u32) -> Option<u32>` reading the thread-local on native (defaulting to `tool_count = 1`, `extruder_count = 1`, `filament_map = [0]`) and delegating to WIT on `wasm32`.
  - `modules/core-modules/machine-gcode-emit/`:
    - Fix `machine-gcode-emit.toml` `[config.schema.nozzle_diameter]` description to state `coFloats` (per-extruder) instead of `coFloat`.
    - Update `modules/core-modules/machine-gcode-emit/src/lib.rs`: replace the `commands.iter().any(|cmd| matches!(cmd, GCodeCommand::ToolChange { .. }))` `is_multi_extruder` stand-in with `slicer_sdk::host::extruder_count() > 1`, and update the doc comment to record that `DEV-168` clause (c) is now closed.
- New contract:
  - WIT (`crates/slicer-schema/wit/deps/config.wit`): `config-view.{get-float-list, get-string-list, for-tool, for-extruder}`.
  - WIT (`crates/slicer-schema/wit/deps/common.wit`): `host-services.{extruder-count, extruder-for-tool}`.
  - Rust (`crates/slicer-ir/src/slice_ir.rs`): `ConfigView::{with_scoped_views, for_tool, for_extruder, get_float_list, get_string_list, require_float_list, require_string_list}`.
  - Rust (`crates/slicer-sdk/src/host.rs`): `extruder_count`, `extruder_for_tool`, `with_tool_topology`.
- Fallout:
  - `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`: verify/extend assertions for `config.wit` and `common.wit` widening.
  - `crates/slicer-wasm-host/tests/contract/{host_services_tdd,typed_config_boundary_tdd,authored_coloring_grant_and_strip_tdd}.rs`: add AC-8, AC-9, AC-N5 cases; update `authored_coloring_grant_and_strip_tdd` to supply host-computed `tool_count` instead of `filament_density: vec![1.24; 3]`.
  - `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs`: update the `is_multi_extruder` timelapse test to exercise `with_tool_topology` (`extruder_count = 2` vs `extruder_count = 1` with a `ToolChange`).
  - `crates/slicer-sdk/tests/host_wrappers_tdd.rs` and `crates/slicer-sdk/tests/test_support_config_view_builder_tdd.rs`: add tests for `for_tool`, `for_extruder`, `get/require_*_list`, `extruder_count`, and `extruder_for_tool`.
- Verify: `cargo test -p slicer-sdk --features test --test host_wrappers_tdd --test test_support_config_view_builder_tdd 2>&1 | tee target/test-output.log`, `cargo test -p slicer-wasm-host --test contract -- host_services_tdd typed_config_boundary_tdd authored_coloring_grant_and_strip_tdd 2>&1 | tee target/test-output.log`, `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`, and `cargo test -p slicer-runtime --test contract -- wit_drift_detection_tdd resolved_config_view_tdd 2>&1 | tee target/test-output.log`
- Done when: WASM and native legs produce identical `ConfigView` child-view and `host-services` results, out-of-range indices return `None`, schema whitelisting holds on child views, and `machine-gcode-emit` uses `extruder_count() > 1`.

## Step 6: Guest WASM rebuild, docs, config-reference regen, and closure gates

- Objective: rebuild all guest WASM artifacts against the widened WIT/SDK, land all normative documentation updates, and pass every repository gate.
- Surface:
  - Rebuild guests: `cargo xtask build-guests` (then verify `cargo xtask build-guests --check` exits `0`).
  - `docs/02_ir_schemas.md`: document `RegionMapIR` `4.0.0` bump (`ResolvedConfig::filament_density: Option<f64>`) and the `3.0.0` legacy decode fixture.
  - `docs/03_wit_and_manifest.md`: document `config-view.{for-tool,for-extruder,get-float-list,get-string-list}`, `host-services.{extruder-count,extruder-for-tool}`, truthful `tool-count`, `extruder_config:<u32>:<key>`, `"extruder"` in `denied_scopes`, and `vector_scope`.
  - `docs/05_module_sdk.md`: document `ConfigView` list/child-view accessors and `slicer_sdk::host::{tool_count, extruder_count, extruder_for_tool, with_tool_topology}`.
  - `docs/config/host-keys.toml` + `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`: add `nozzle_diameter` and `filament_map` under `[host_runtime]`.
  - `docs/DEVIATION_LOG.md`: close `DEV-168` clause (c) with evidence.
  - `docs/adr/0075-two-tier-extruder-and-tool-config-model.md`: mark implemented by `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`.
  - `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs` and check `cargo xtask gen-config-docs --check`.
- Verify:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-fmt`
  - `cargo xtask check-literals`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask gen-config-docs --check`
  - `cargo xtask build-guests --check` (verify exit code `0`)
  - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd 2>&1 | tee target/test-output.log`
  - `cargo xtask test --summary --workspace` (final closure gate, only after all narrow commands pass)
- Done when: every verification command and `cargo xtask test --summary --workspace` exit `0`, guests are fresh (`--check` exit `0`), and `packet.spec.md` `status` is ready to flip to `implemented` on closure.
