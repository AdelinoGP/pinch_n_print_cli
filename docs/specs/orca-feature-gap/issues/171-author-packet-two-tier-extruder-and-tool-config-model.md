# 171 — Author packet — two-tier Extruder and Tool config model

Type: task
Status: resolved
Assignee: wayfinder session (7bc04b51-67c6-43ed-b86d-a5941afc63b5) — claimed & resolved 2026-11-27
Blocked by: — (graduated 2026-11-27 from [125](./125-rule-per-tool-config-model.md))
Packet standard: two-file `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` (`packet.spec.md` + `implementation-plan.md`), Authoring Rules 1–6 + `docs/22_test_quality.md` — do not author a legacy 5-file packet (map Notes ruling 2).
Map: ../map.md

## Question

Author a two-file spec packet under `docs/spec_packets/orca-feature-gaps_<NN>_<slug>/`
implementing **[ADR-0075](../../../adr/0075-two-tier-extruder-and-tool-config-model.md)**
(settled by [125 — Rule on the port's per-tool (filament / extruder) config model](./125-rule-per-tool-config-model.md)).

### Required scope (from ADR-0075)

1. **Two-tier `ConfigScope` & wire encoding (`slicer-config`, `slicer-ir`, `slicer-scheduler`):**
   - Add `ConfigScope::Extruder(u32)` with precedence
     `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`.
   - Decode `extruder_config:<u32>:<key>` in `decode_wire_key` (`crates/slicer-config/src/ingestion.rs`, fatal `ConfigIngestionError::MalformedScopeKey` on bad syntax).
   - Add `"extruder"` to `ALLOWED_DENIED_SCOPES` (`crates/slicer-config/src/lib.rs`) and define `EXTRUDER_CAPABLE_SCOPES` alongside `TOOL_CAPABLE_SCOPES`.
2. **Registry-driven Orca array explosion (`vector_scope`):**
   - Add `vector_scope: "none" | "tool" | "extruder"` (default `"none"`) to `RegistryEntry` (`crates/slicer-config/src/lib.rs`), host key channels (`crates/slicer-ir/src/resolved_config.rs`), and module manifest schema parsing (`crates/slicer-scheduler/src/manifest.rs`), reconciled across declarers like `type` (fatal load error on disagreement).
   - In `ConfigIngestor::tolerant`: explode JSON arrays on `vector_scope = "tool" | "extruder"` scalar keys so `arr[0]` sets `Global` **only** (never `scope(0)`), `arr[1..N]` sets `scope(1..N)`, explicit `tool_config:<idx>:<key>` / `extruder_config:<idx>:<key>` (including index `0`) wins over array-exploded entries, empty `[]` is treated as unset with `IngestionWarning`, and `arr.len()` feeds count derivation. Keep `machine_max_*` at `vector_scope = "none"`. Keep strict `ConfigIngestor::new` rejecting arrays on scalar keys for object/modifier deltas.
   - Mark existing per-filament / per-extruder scalar keys (`filament_diameter`, `filament_density`, `retract_length`, `enable_pressure_advance`, `pressure_advance`, `filament_max_volumetric_speed`, `filament_flush_temp`, `filament_flush_volumetric_speed`, `nozzle_diameter`, etc.) with their canonical `vector_scope` so multi-element Orca 3MFs stop silently collapsing tools `1..N` to element `0`.
3. **`filament_map`, `tool_count`, and `extruder_count`:**
   - Ingest `filament_map` (Orca 1-based `coInts`) as 0-based `Vec<u32>` with fatal bounds validation against `extruder_count` (`0` or `> extruder_count` rejected).
   - Implement canonical unauthored fallback (`extruder_count == 1` → all tools map to `Extruder(0)`; `extruder_count > 1` → 1:1 `Tool(f) → Extruder(f)`, validated if `tool_count > extruder_count` without `filament_map`).
   - Compute `tool_count` and `extruder_count` (each min `1`) host-side during scope resolution — completely decoupled from `filament_density` and module declaration whitelists.
4. **`filament_density` migration + `RegionMapIR` wire bump + `nozzle_diameter` promotion:**
   - Migrate `filament_density` from `Vec<f64>` on `ResolvedConfig` to scalar + `ConfigScope::Tool(u32)` (`vector_scope = "tool"`), bumping `RegionMapIR`'s wire version and updating `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs` + migration/decode contract tests.
   - Promote `nozzle_diameter` to `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `type = "float"`, default `0.4`, `vector_scope = "extruder"`, stored in `ResolvedConfig.extensions`), extend `ExpansionContext` (`crates/slicer-config/src/lib.rs`) with `extruder_bases` alongside `tool_bases`, and retire the raw `config_source.get("nozzle_diameter")` read in `run_slice_shared` (`crates/slicer-runtime/src/run.rs`). Also fix the per-tool E-axis `filament_diameter` straggler in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) and the `machine-gcode-emit` `nozzle_diameter` manifest description / `is_multi_extruder` comment noted in [118's asset](./118-asset-per-tool-config-inventory.md).
5. **Unpainted-region tool identity (`slicer-core`, `slicer-runtime`):**
   - Unify `execute_region_mapping_inner` (`crates/slicer-core/src/algos/region_mapping.rs`) with `LayerSelection` / `layer_executor` (`("material", PaintValue::ToolIndex(n))` paint chain → `extensions["extruder"]` → `0`) and precompute `target_configs` in `resolve_runtime_scopes` (`crates/slicer-runtime/src/run.rs`) for all object/modifier-referenced tools (resolving `Extruder(filament_map(f)) < Tool(f)`).
6. **WIT & SDK module-boundary surface (`slicer-schema`, `slicer-ir`, `slicer-wasm-host`, `slicer-sdk`, guests):**
   - `slicer:common/host-services` (`crates/slicer-schema/wit/deps/common.wit`): wire truthful host-computed `tool-count() -> u32`; add `extruder-count() -> u32` and `extruder-for-tool(tool-index: u32) -> option<u32>`.
   - `slicer:config/config-types.config-view` (`crates/slicer-schema/wit/deps/config.wit`): add `for-tool(tool-index: u32) -> option<config-view>`, `for-extruder(extruder-index: u32) -> option<config-view>` (both pre-filtered by the calling module's declared `[config.schema]` whitelist), and typed `get-float-list` / `get-string-list` (plus fail-closed Rust `require_float_list` / `require_string_list` on `ConfigView` in `crates/slicer-ir/src/slice_ir.rs`).
   - Include guest WASM freshness (`cargo xtask build-guests`) and docs (`docs/02_ir_schemas.md`, `docs/03_wit_and_manifest.md`, `docs/05_module_sdk.md`, `docs/config/host-keys.toml`) updates in the packet's implementation plan.

### Authoring obligations

- Re-derive the next free `orca-feature-gaps_<NN>_` packet number from `docs/spec_packets/` at claim time.
- Check whether `filament_map` itself should be declared in this packet (as the live indirection seam driving `Extruder(e) < Tool(f)` and `extruder-for-tool`) and update [147](./147-author-packet-p83-filament-map-refiled.md) accordingly if `filament_map` lands here (leaving `filament_map_mode` and grouping engine to 147).
- Follow Authoring Rules 1–6 and `docs/22_test_quality.md`.

## Answer

**Authored two-file spec packet `docs/spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/` (`status: draft`) on 2026-11-27.** No production code changed; no packet code has landed yet.

### Packet summary

- **Directory:** [`docs/spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/`](../../../spec_packets/orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`packet.spec.md` + `implementation-plan.md`, 6 ordered compiling steps + Step 0 preflight, 10 positive ACs + 5 negative ACs).
- **Key grounding refinements discovered from the tree:**
  - `ResolvedConfig::filament_density` migrates to `Option<f64>` (not `f64`), preserving the locked `gcode_weight_grams` absence invariant when unauthored (`crates/slicer-runtime/tests/integration/progress_events_tdd.rs`) while bumping `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` (`3.0.0` → `4.0.0`) with the frozen `3.0.0` postcard decode fixture preserved via `LegacyResolvedConfig`.
  - `#[slicer_module]` (`crates/slicer-macros/src/lib.rs::__slicer_adapt_config`) eagerly adapts WIT `config-view` into `slicer_ir::ConfigView`, so adding non-recursive `tool_views` / `extruder_views` and typed list accessors directly on `slicer_ir::ConfigView` (hydrated from WIT `config-view.{for-tool,for-extruder}` on `wasm32` and attached alongside a thread-local `ToolTopologyScope` on native dispatch) gives byte-identical WASM ↔ native parity without changing any stage signature.
  - `filament_map` is declared in `HOST_RUNTIME_KEYS` inside packet 54 as the live indirection seam driving `Extruder(e) < Tool(f)` and `host-services::extruder-for-tool`; [147](./147-author-packet-p83-filament-map-refiled.md) is annotated accordingly (retaining `filament_map_mode` and the multi-nozzle grouping engine).
  - `host-services::extruder-count() > 1` wires into `machine-gcode-emit`'s `is_multi_extruder` timelapse gate, closing `DEV-168` clause (c).
  - `OrcaSlicerDocumented/` was outside the active subagent sandbox during authoring; canonical citations draw from the previously verified oracle groundings in tickets 28, 39, 47, 90, 118, and `crates/slicer-ir/src/resolved_config.rs` (noted in `packet.spec.md`).

### Inline Preflight (`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`)

| # | Check | Result | Offending items |
|---|-------|--------|-----------------|
| 1 | Symbols | PASS | All 50 cited paths and pre-existing symbols verified against disk |
| 2 | WIT/IR identifiers | PASS | `config.wit`, `common.wit`, `RegionMapIR`, `ConfigView`, `PaintValue::ToolIndex` exact |
| 3 | Schema versions | PASS | ACs assert `Option<f64>` + bump above frozen `3.0.0` (no literal future version in ACs); plan targets `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` (`3.0.0` → `4.0.0`) |
| 4 | ADRs | PASS | Conforms to ADRs 0067–0069 and implements accepted ADR-0075 |
| 5 | Deviation IDs | PASS | `DEV-168` verified in `docs/DEVIATION_LOG.md`; clause (c) target close matches |
| 6 | Prerequisites | PASS | No unimplemented packet prerequisites; ADR-0067–0069 + ticket 162 landed on HEAD |
| 7 | Test targets | PASS | Every cited test binary and aggregator `mod` verified; `--features host-algos` (`slicer-core`) and `--features test` (`slicer-sdk`) included |
| 8 | Criteria | PASS | 10 positive + 5 negative checkable ACs; zero `cargo test --workspace` in ACs |
| 9 | Fallout | PASS | Struct-literal sites, `scope_eligibility_tdd`, `region_map_versioned_decode_tdd`, `wit_drift_detection_tdd`, `authored_coloring_grant_and_strip_tdd`, `machine_gcode_emit_tdd` all enumerated |
| 10 | Docs impact | PASS | 7 concrete doc targets with verification greps |
| 11 | Completeness | PASS | Zero placeholders, `TBD`, template brackets, frozen ledger counts, or `[BLOCK]` open questions |

**Verdict:** PREFLIGHT PASS (11/11, inline — run `/spec-review orca-feature-gaps_54_two-tier-extruder-and-tool-config-model --preflight` for an optional cold re-check, then `/swarm orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` to implement).

*Downstream note:* tickets `119`, `136`–`139`, `141`–`144`, `146`, `147` (and `145` transitively) plus `172` remain gated on packet `orca-feature-gaps_54_two-tier-extruder-and-tool-config-model` reaching `status: implemented` (off-map `/swarm` execution), not merely packet authoring.
