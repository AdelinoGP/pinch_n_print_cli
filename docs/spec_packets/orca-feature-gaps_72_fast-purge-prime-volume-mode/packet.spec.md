---
packet: orca-feature-gaps_72_fast-purge-prime-volume-mode
status: implemented
---

# Fast-purge and `prime_volume_mode` control

## Goal

Close **P95** (ticket [233](../../specs/orca-feature-gap/issues/233-author-packet-p95-fast-purge-prime-volume-mode.md), Cluster 1d from [165](../../specs/orca-feature-gap/issues/165-audit-post-snapshot-upstream-additions.md)) on top of the implemented ADR-0075 seams from [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md), the per-tool placeholder seam from draft [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md), and the prime-tower depth/volume seam from draft [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md). Zero declaration-only keys (Rule 1), zero `ORCA_CONFIG_PADDING` edits (Rule 2), zero new core modules, zero WIT changes, and zero new typed `ResolvedConfig` fields:

1. Co-declare `prime_volume_mode` (`enum`: `["Default", "Saving", "Fast"]`, default `"Default"`, `vector_scope = "none"`, `config_block = false`) identically in `modules/core-modules/wipe-tower/wipe-tower.toml` and `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`.
2. Declare and wire `flush_multiplier_fast` (`float`, default `1.2`, `min = 0.0`, **`vector_scope = "extruder"`**, `config_block = false`) in `modules/core-modules/wipe-tower/` so `prime_volume_mode == "Fast"` scales `flush_volumes_matrix` entries by the incoming tool's mapped extruder (`slicer_sdk::host::extruder_for_tool`) multiplier, and `prime_volume_mode == "Saving"` overrides the prime-volume fallback (`prime_volume` / `filament_prime_volume`) to canonical `15.0` mm³.
3. Declare and wire `filament_flush_temp_fast` (`int`, default `0`, `[0, 1500]`, `vector_scope = "tool"`, `config_block = false`) in `modules/core-modules/machine-gcode-emit/` and populate canonical's derived `[flush_temperatures]` / `[flush_temperatures[i]]` placeholder vector (falling back to `nozzle_temperature_range_high(t)` when the selected flush temperature is `0`), switching from `filament_flush_temp` to `filament_flush_temp_fast` when `prime_volume_mode == "Fast"`.
4. Keep `prime_volume_mode = "Default"` **byte-identical** — including `CONFIG_BLOCK`, via `config_block = false` (`omit_from_config_block = true`), mirroring canonical `GCode::append_full_config`'s `banned_keys`.

## Why

- Ticket [165](../../specs/orca-feature-gap/issues/165-audit-post-snapshot-upstream-additions.md) audited all three keys live in `OrcaSlicerDocumented/src/libslic3r/` (Rule 3 pass), and the 2026-12-04 HITL Cluster 1d ruling queued them together post-`171`/`209`.
- **Canonical oracle corrections found while authoring this packet:**
  1. **`flush_multiplier_fast` is `vector_scope = "extruder"`, not `"tool"`:** Ticket [233](../../specs/orca-feature-gap/issues/233-author-packet-p95-fast-purge-prime-volume-mode.md) and the ticket 165 asset listed `vector_scope = "tool"`, but every slicing-pipeline read site in `OrcaSlicerDocumented` (`Print.cpp::Print::_make_wipe_tower`, `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `GCode/ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `PresetBundle.cpp::PresetBundle::get_full_flush_matrix`, and `GCode.cpp::GCode::append_full_config`) indexes `flush_multiplier_fast` by **`extruder_id` / `nozzle_id`**. Using `VectorScope::Extruder` + `slicer_sdk::host::extruder_for_tool(to_tool)` makes single-extruder AMS prints share extruder 0's multiplier across tools and dual-extruder prints follow `filament_map`.
  2. **Enclosing function name in `GCode.cpp`:** Ticket [233](../../specs/orca-feature-gap/issues/233-author-packet-p95-fast-purge-prime-volume-mode.md) cited `WipeTowerIntegration::tool_change`, which does not exist in `OrcaSlicerDocumented/src/libslic3r/GCode.cpp`. The actual read site is **`WipeTowerIntegration::append_tcr`**.
  3. **Derived placeholder is plural `flush_temperatures`, not `filament_flush_temp`:** All three `GCode.cpp` read sites (`GCode::update_placeholder_parser_with_variant_params`, `GCode::set_extruder`, `WipeTowerIntegration::append_tcr`) switch the derived `flush_temperatures` vector placeholder between `filament_flush_temp` and `filament_flush_temp_fast` (with `0` → `nozzle_temperature_range_high`); raw `filament_flush_temp` is never overwritten.
  4. **All three keys are excluded from canonical's G-code `CONFIG_BLOCK`:** `GCode.cpp::GCode::append_full_config` lists `"prime_volume_mode"`, `"flush_multiplier_fast"`, and `"filament_flush_temp_fast"` in `banned_keys` specifically to keep default prints byte-identical. Setting `config_block = false` in both manifests reproduces that exact contract in `crates/slicer-scheduler/src/manifest.rs` and `crates/slicer-config/src/lib.rs`.
- **Zero `ORCA_CONFIG_PADDING` collision (Rule 2):** confirmed against `ORCA_CONFIG_PADDING` and `ORCA_CONFIG_REJECTED_KEYS` in `crates/slicer-gcode/src/serialize.rs` — none of the three keys appears in either table.
- **Zero new host/WIT plumbing:** `VectorScope::Tool`, `VectorScope::Extruder`, `ConfigView::for_tool`, `ConfigView::for_extruder`, `slicer_sdk::host::tool_count`, `slicer_sdk::host::extruder_count`, `slicer_sdk::host::extruder_for_tool`, and manifest `config_block = false` (`omit_from_config_block`) are all already implemented on `master`.

## Scope

- In:
  - `modules/core-modules/wipe-tower/wipe-tower.toml`: add `[config.schema.prime_volume_mode]` and `[config.schema.flush_multiplier_fast]` (both `config_block = false`).
  - `modules/core-modules/wipe-tower/src/lib.rs`:
    - Add `PrimeVolumeMode` enum (`Default`, `Saving`, `Fast`) and constant `SAVING_PRIME_VOLUME_MM3: f32 = 15.0` (canonical `Print.cpp::Print::_make_wipe_tower` and `GCode/WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`).
    - Read `prime_volume_mode` (default `Default`) and per-extruder `flush_multiplier_fast` (`0..slicer_sdk::host::extruder_count()` via `config.for_extruder(e)`, falling back to root `config.get("flush_multiplier_fast")`, then `DEFAULT_FLUSH_MULTIPLIER_FAST = 1.2`) in `WipeTower::from_config`.
    - Update `WipeTower::purge_volume_for(from_tool, to_tool)` (and packet 20's `plan_tower_depths` consumer) so:
      - `Default`: matrix × `self.flush_multiplier`, or `filament_prime_volume(to_tool).unwrap_or(self.purge_volume)`.
      - `Saving`: matrix × `self.flush_multiplier` (unchanged), or `SAVING_PRIME_VOLUME_MM3` (`15.0` mm³, overriding both `prime_volume` and `filament_prime_volume`).
      - `Fast`: matrix × `self.flush_multiplier_fast_for(to_tool)` (mapped via `slicer_sdk::host::extruder_for_tool(to_tool).unwrap_or(0)`), or `filament_prime_volume(to_tool).unwrap_or(self.purge_volume)` (unchanged).
    - Keep `grab_length`, `flush_into_*` absorption, and `filament_minimal_purge_on_wipe_tower` floor running unchanged after `base` in all three modes.
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: add `[config.schema.prime_volume_mode]` (identical co-declaration) and `[config.schema.filament_flush_temp_fast]` (`config_block = false`, `vector_scope = "tool"`).
  - `modules/core-modules/machine-gcode-emit/src/lib.rs`:
    - Build derived vector `flush_temperatures` in packet 66's `vector_lookup` (and scalar index 0 in `base_lookup`) over `0..slicer_sdk::host::tool_count()`: read `filament_flush_temp_fast(t)` when `prime_volume_mode == "Fast"` else `filament_flush_temp(t)`; if `0`, fall back to `nozzle_temperature_range_high(t)`.
    - Keep raw `[filament_flush_temp]` (with its existing zero fallback) and expose raw `[filament_flush_temp_fast]` / `[filament_flush_temp_fast[i]]` via the existing config sweep.
  - Tests:
    - NEW `modules/core-modules/wipe-tower/tests/fast_purge_config_schema_tdd.rs` (reusing packet 20's `toml` dev-dependency).
    - NEW `modules/core-modules/machine-gcode-emit/tests/fast_purge_config_schema_tdd.rs`.
    - Extend `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (`Default` / `Saving` / `Fast` purge volumes, per-extruder `flush_multiplier_fast` via `filament_map`, `grab_length` & `minimal_purge` composition, inertness when matrix absent).
    - Extend `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (`[flush_temperatures]` / `[flush_temperatures[i]]` switching on `Fast`, `0` fallback to `nozzle_temperature_range_high`, `Saving`/`Default` parity, raw `[filament_flush_temp]` invariance).
    - Extend `crates/slicer-config/tests/registry_assembly_tdd.rs` (co-declared `prime_volume_mode` reconciliation, `omit_from_config_block == true` for all 3 keys, `VectorScope::Extruder` for `flush_multiplier_fast`, `VectorScope::Tool` for `filament_flush_temp_fast`).
    - Extend `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (enum rejection, negative `flush_multiplier_fast`, out-of-range `filament_flush_temp_fast`, denied scopes).
    - Extend `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs` (2-tool `run_slice` verifying `CONFIG_BLOCK` omits all 3 keys and `Default` output is byte-identical).
  - Rebuild `wipe-tower` and `machine-gcode-emit` guest WASM via `cargo xtask build-guests`.
  - Regenerate `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
- Out:
  - Aligning existing `flush_multiplier` (`modules/core-modules/wipe-tower/wipe-tower.toml`) from scalar `float` to `vector_scope = "extruder"` and supporting `E` blocks of `N*N` in `flush_volumes_matrix` (Rule 9 deferral draft returned to orchestrator with ticket 233).
  - `ToolOrdering::reorder_extruders_for_minimum_flush_volume` and `PresetBundle::get_full_flush_matrix` fast-mode wiring, plus `GCode::append_full_config`'s pre-dump `flush_volumes_matrix` scaling (no equivalent passes in-tree; Rule 9 deferral draft).
  - Splitting `WipeTower::purge_volume_for` into independent Type1/dual-channel `wipe_volume_ec` / `wipe_volume_nc` + `volume_to_purge` parameters and `WipeTowerEstimate::estimate_wipe_tower_footprint` (Rule 9 deferral draft).
  - Multi-nozzle variant-slot indexing (`fi = get_filament_config_index(idx)`) for `filament_flush_temp_fast` (depends on [235](../../specs/orca-feature-gap/issues/235-author-adr-and-packet-p97-multi-nozzle-hotend-changer-engine.md) / P97; until then `fi == idx == tool`).
  - Zero `ORCA_CONFIG_PADDING` edits (Rule 2), zero edits to `crates/slicer-ir/src/resolved_config.rs` (ADR-0075 manifest-declared extension keys suffice), zero WIT or `RegionMapIR` changes.

## Depends on

- [`orca-feature-gaps_54_two-tier-extruder-and-tool-config-model`](../orca-feature-gaps_54_two-tier-extruder-and-tool-config-model/packet.spec.md) (`status: implemented`) — supplies `VectorScope::Tool`, `VectorScope::Extruder`, `ConfigView::for_tool`, `ConfigView::for_extruder`, `slicer_sdk::host::tool_count`, `slicer_sdk::host::extruder_count`, and `slicer_sdk::host::extruder_for_tool`.
- [`orca-feature-gaps_66_per-filament-nozzle-chamber-temperature`](../orca-feature-gaps_66_per-filament-nozzle-chamber-temperature/packet.spec.md) (`status: draft`, must land first) — supplies `vector_lookup`, `[key[i]]` placeholder substitution in `substitute_placeholders`, and `tool_config_value` in `modules/core-modules/machine-gcode-emit/src/lib.rs`.
- [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) (`status: draft`, recommended before 72) — supplies `filament_prime_volume` (overridden to `15.0` mm³ under `Saving`), `plan_tower_depths`, and `toml` in `modules/core-modules/wipe-tower/Cargo.toml` `[dev-dependencies]`.
- Recommended landing order: `66` → `20` → `72` (orthogonal to `03` / `04` / `67`; `filament_minimal_purge_on_wipe_tower` floor runs after `purge_volume_for` regardless of `67`).

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

### Key disposition table (Authoring Rules 1, 3, 4, 6)

Zero declaration-only keys. Scope aliases:
- `WHOLE_PRINT_ONLY = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`
- `EXTRUDER_CAPABLE = ["object", "layer_range", "modifier", "paint_semantic"]`
- `TOOL_CAPABLE = ["object", "layer_range", "modifier", "paint_semantic"]`

| Key | Owner(s) | Type | Default | Bounds / values | `vector_scope` | `config_block` | `denied_scopes` | Canonical read site (`OrcaSlicerDocumented`) | Non-default AC |
|---|---|---|---|---|---|---|---|---|---|
| `prime_volume_mode` | `wipe-tower`, `machine-gcode-emit` *(co-decl)* | `enum` | `"Default"` | `["Default", "Saving", "Fast"]` | `"none"` | `false` | `WHOLE_PRINT_ONLY` | `Print.cpp::Print::_make_wipe_tower`, `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `GCode/ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `GCode/WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`, `GCode.cpp::GCode::update_placeholder_parser_with_variant_params`, `GCode.cpp::GCode::set_extruder`, `GCode.cpp::WipeTowerIntegration::append_tcr`, `GCode.cpp::GCode::append_full_config`, `PresetBundle.cpp::PresetBundle::get_full_flush_matrix` | AC-2, AC-3, AC-4, AC-5 |
| `flush_multiplier_fast` | `wipe-tower` | `float` | `1.2` | `min = 0.0` *(ticket 113 rule; matches `flush_multiplier`)* | `"extruder"` *(oracle correction vs ticket 233)* | `false` | `EXTRUDER_CAPABLE` | `Print.cpp::Print::_make_wipe_tower`, `GCode/ToolOrdering.cpp::prepare_flush_matrices`, `GCode/ToolOrdering.cpp::reorder_extruders_for_minimum_flush_volume`, `GCode.cpp::GCode::append_full_config`, `PresetBundle.cpp::PresetBundle::get_full_flush_matrix` | AC-3, AC-4, AC-N1, AC-N2 |
| `filament_flush_temp_fast` | `machine-gcode-emit` | `int` | `0` | `[0, 1500]` (`max_temp = 1500`) | `"tool"` | `false` | `TOOL_CAPABLE` | `GCode.cpp::GCode::update_placeholder_parser_with_variant_params`, `GCode.cpp::GCode::set_extruder`, `GCode.cpp::WipeTowerIntegration::append_tcr` *(not `tool_change`)* | AC-5, AC-N1, AC-N3 |

Note on `config_block = false`: `crates/slicer-scheduler/src/manifest.rs` parses `config_block = false` into `ConfigFieldEntry.omit_from_config_block = true`, and `crates/slicer-config/src/lib.rs` reconciles co-declarations via `.any(|declaration| declaration.omit_from_config_block)`. `ConfigSchemaRegistry::config_block_map` and `config_block_map_with_scopes` skip every entry with `omit_from_config_block == true`, matching `GCode.cpp::GCode::append_full_config`'s `banned_keys` and keeping default slices byte-identical.

### Exact mode matrix & canonical arithmetic

| Mode | `prime_volume` / `filament_prime_volume` | `flush_volumes_matrix` multiplier | `flush_temperatures[t]` placeholder |
|---|---|---|---|
| `"Default"` *(default)* | `filament_prime_volume(to_tool).unwrap_or(prime_volume)` | `flush_multiplier` *(current scalar `0.3`)* | `filament_flush_temp(t)` *(if `0` → `nozzle_temperature_range_high(t)`)* |
| `"Saving"` | **`15.0` mm³** (`SAVING_PRIME_VOLUME_MM3`) | `flush_multiplier` *(unchanged)* | `filament_flush_temp(t)` *(if `0` → `nozzle_temperature_range_high(t)`)* |
| `"Fast"` | `filament_prime_volume(to_tool).unwrap_or(prime_volume)` *(unchanged)* | **`flush_multiplier_fast(extruder_for_tool(to_tool))`** *(default `1.2`)* | **`filament_flush_temp_fast(t)`** *(if `0` → `nozzle_temperature_range_high(t)`)* |

1. **`wipe-tower` volume calculation (`WipeTower::purge_volume_for`):**
   ```rust
   const DEFAULT_FLUSH_MULTIPLIER_FAST: f32 = 1.2;
   const SAVING_PRIME_VOLUME_MM3: f32 = 15.0;

   let base = match self.flush_volumes.get(from).and_then(|row| row.get(to)) {
       Some(v) => {
           let mult = match self.prime_volume_mode {
               PrimeVolumeMode::Fast => self.flush_multiplier_fast_for(to_tool),
               PrimeVolumeMode::Default | PrimeVolumeMode::Saving => self.flush_multiplier,
           };
           v * mult
       }
       None => match self.prime_volume_mode {
           PrimeVolumeMode::Saving => SAVING_PRIME_VOLUME_MM3,
           PrimeVolumeMode::Default | PrimeVolumeMode::Fast => self.prime_volume_for(to_tool),
       },
   };
   (base - self.grab_length * GRAB_CROSS_SECTION).max(0.0)
   ```
   - `flush_multiplier_fast_for(to_tool)` looks up `extruder = slicer_sdk::host::extruder_for_tool(to_tool).unwrap_or(0)`, then `self.flush_multiplier_fast.get(extruder as usize).or_else(|| self.flush_multiplier_fast.first()).copied().unwrap_or(DEFAULT_FLUSH_MULTIPLIER_FAST)`.
   - In `WipeTower::from_config`, `flush_multiplier_fast` is collected over `0..slicer_sdk::host::extruder_count().max(1)` via `config.for_extruder(e).and_then(|v| v.get("flush_multiplier_fast")).or_else(|| config.get("flush_multiplier_fast"))`.
   - `WipeTower::from_config` rejects any unknown `prime_volume_mode` string fatally (defensive guard matching `manifest.rs` enum validation).
   - Post-`base` steps are unchanged in all three modes: subtract `grab_length * 2.4` (clamped `>= 0.0`), subtract flush-into absorption, floor at `filament_minimal_purge_on_wipe_tower(to_tool)`.
   - `purge_depth_for` and `generate_purge_paths` both call `effective_purge_volume`, which calls `purge_volume_for`, so the bed-bounds check and emitted geometry stay locked together.

2. **`machine-gcode-emit` derived placeholder (`flush_temperatures`):**
   - Read `prime_volume_mode` from `config.get("prime_volume_mode")` (absent or `"Default"` / `"Saving"` → `use_fast_flush = false`; `"Fast"` → `use_fast_flush = true`).
   - For each `t in 0..slicer_sdk::host::tool_count().max(1)`:
     - `let key = if use_fast_flush { "filament_flush_temp_fast" } else { "filament_flush_temp" };`
     - Read `raw = tool_config_value(config, t, key)` formatted as integer (reusing packet 66's `tool_config_value`).
     - If absent or `placeholder_is_zero(&raw)`, fall back to `tool_config_value(config, t, "nozzle_temperature_range_high")`.
     - Push into `flush_temps: Vec<String>`.
   - Insert `vector_lookup.insert("flush_temperatures".to_string(), flush_temps)` and `base_lookup.insert("flush_temperatures".to_string(), flush_temps[0].clone())` (if non-empty).
   - Also allow `[filament_flush_temp_fast]` / `[filament_flush_temp_fast[i]]` to resolve raw values via packet 66's generic `vector_lookup` sweep over `vector_scope = "tool"` keys.
   - Leave `[filament_flush_temp]` unchanged (raw `filament_flush_temp` with existing zero fallback), matching canonical `GCode.cpp`.

### Recorded divergences (re-derive `DEV-###` IDs at closure via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`)

- **Single-channel `purge_volume_for` under `Saving`:** When `flush_volumes_matrix` is supplied, `wipe-tower` uses `matrix * flush_multiplier` (matching canonical's `volume_to_purge`, which `Saving` does not change); `Saving`'s `15.0` mm³ prime-volume cap applies on the `prime_volume` / `filament_prime_volume` path when no flush matrix is supplied, until/if dual-channel `plan_toolchange` lands.
- **No `flush_multiplier` extruder vector migration in this packet:** `flush_multiplier_fast` uses canonical `vector_scope = "extruder"` directly; pre-existing scalar `flush_multiplier` and single `N*N` `flush_volumes_matrix` stay unchanged here (Rule 9 deferral draft returned with ticket 233).
- **Non-negative `min = 0.0` on `flush_multiplier_fast`:** canonical `PrintConfig.cpp` sets no `min` on `flush_multiplier_fast` (or `flush_multiplier`); enforced here per ticket 113 rule to match `wipe-tower.toml`'s existing `flush_multiplier`.
- **`fi == idx == tool` for `filament_flush_temp_fast`:** canonical `WipeTowerIntegration::append_tcr` and `GCode::set_extruder` resolve `filament_flush_temp_fast.get_at(get_filament_config_index(idx))` while `nozzle_temperature_range_high.get_at(idx)` uses raw `idx`; without P97 multi-nozzle variant slots, `fi == idx == tool`.

### Guest WASM & coordinate constraints

- Editing `wipe-tower/{wipe-tower.toml, src/lib.rs}` and `machine-gcode-emit/{machine-gcode-emit.toml, src/lib.rs}` dirties both guests. Run `cargo xtask build-guests --check` and judge strictly by exit code (`0` fresh, `1` stale, `3` infra error; `AGENTS.md` §Guest WASM Staleness).
- `wipe-tower` operates in plain mm floats (`docs/08_coordinate_system.md`); no `scale_()` / `unscale()`.

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` by file + function name (never line numbers):

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.hpp` `enum PrimeVolumeMode`, `filament_flush_temp_fast`, `prime_volume_mode`, `flush_multiplier_fast`.
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` `s_keys_map_PrimeVolumeMode`, `PrintConfigDef::init_fff_params` (`filament_flush_temp_fast`, `flush_multiplier`, `flush_multiplier_fast`, `prime_volume_mode`, `max_temp = 1500`).
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` `Print::_make_wipe_tower` (`flush_multiplier_fast.get_at(extruder_id)` on `pvmFast`; `wipe_volume_ec = 15.f; wipe_volume_nc = 15.f;` on `pvmSaving`).
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` `prepare_flush_matrices` and `ToolOrdering::reorder_extruders_for_minimum_flush_volume` (`flush_multiplier_fast` indexed by `nozzle_id`).
- `OrcaSlicerDocumented/src/libslic3r/GCode/WipeTowerEstimate.cpp` `estimate_wipe_tower_footprint` (`saving_mode` sets `purge.prime_volume = 15.f`).
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` `WipeTowerIntegration::append_tcr`, `GCode::update_placeholder_parser_with_variant_params`, and `GCode::set_extruder` (`use_fast_flush` switches `flush_temperatures` from `filament_flush_temp` to `filament_flush_temp_fast` with `0` → `nozzle_temperature_range_high`); `GCode::append_full_config` (`banned_keys` excludes all three keys from `CONFIG_BLOCK` while still reading `flush_multiplier_fast` to scale the dumped matrix).
- `OrcaSlicerDocumented/src/libslic3r/PresetBundle.cpp` `PresetBundle::get_full_flush_matrix` (`use_fast` reads `flush_multiplier_fast` indexed by `extruder_id`).

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent hand-derived expectations, no self-referential oracles, no vacuous loops, no silent skips, and test comments naming the canonical oracle function.

- **AC-1** Manifest schema guards & registry reconciliation.
  - `wipe-tower.toml` declares `prime_volume_mode` (`enum`, `["Default", "Saving", "Fast"]`, `"Default"`, `vector_scope = "none"`, `config_block = false`, `WHOLE_PRINT_ONLY`) and `flush_multiplier_fast` (`float`, `1.2`, `min = 0.0`, `vector_scope = "extruder"`, `config_block = false`, `EXTRUDER_CAPABLE`).
  - `machine-gcode-emit.toml` co-declares `prime_volume_mode` identically and declares `filament_flush_temp_fast` (`int`, `0`, `[0, 1500]`, `vector_scope = "tool"`, `config_block = false`, `TOOL_CAPABLE`).
  - `assemble_registry` reconciles both `prime_volume_mode` declarations with zero warnings and marks all three keys `omit_from_config_block == true`.
  - `cargo test -p wipe-tower --test fast_purge_config_schema_tdd`, `cargo test -p machine-gcode-emit --test fast_purge_config_schema_tdd`, and `cargo test -p slicer-config --test registry_assembly_tdd -- fast_purge_keys_reconcile`
- **AC-2** `Saving` mode overrides prime volume to `15.0` mm³ (`Print.cpp::Print::_make_wipe_tower`, `WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`).
  - Without `flush_volumes_matrix`, with `prime_volume = 45.0` (and with packet 20's `filament_prime_volume = 90.0` once landed), `prime_volume_mode = "Default"` yields `purge_volume_for(0, 1) == 45.0` (or `90.0`), while `"Saving"` yields `15.0` mm³ and proportionally shallower scan-line purge box (`rows = trunc(15.0 / (0.4 * 0.2 * 60.0)) + 1 = 4` vs `trunc(45.0 / 4.8) + 1 = 10`).
  - With `flush_volumes_matrix = [0, 200, 200, 0]` and `flush_multiplier = 0.3`, `"Saving"` keeps `purge_volume_for(0, 1) == 60.0` (identical to `"Default"` — `Saving` does not change `flush_multiplier`).
  - `grab_length = 1.0` (`-2.4` mm³) yields `12.6` mm³ in `Saving` before `minimal_purge_for` (`15.0` floor brings `effective_purge_volume` back to `15.0`, and `minimal_purge = 5.0` keeps `12.6`).
  - `cargo test -p wipe-tower --test wipe_tower_tdd -- prime_volume_mode_saving`
- **AC-3** `Fast` mode selects `flush_multiplier_fast` (`Print.cpp::Print::_make_wipe_tower`, `ToolOrdering.cpp::prepare_flush_matrices`).
  - With `flush_volumes_matrix = [0, 200, 200, 0]`, `flush_multiplier = 0.3`, `flush_multiplier_fast = 1.2` (default): `"Default"` yields `60.0` mm³ (`rows = 13`), `"Fast"` yields `240.0` mm³ (`rows = 51`), and raising `flush_multiplier_fast = 1.5` yields `300.0` mm³ (`rows = 63`).
  - With `flush_volumes_matrix` absent, `"Fast"` leaves `purge_volume_for` equal to `"Default"` (`45.0` mm³ — multiplier scales matrix entries only).
  - `cargo test -p wipe-tower --test wipe_tower_tdd -- prime_volume_mode_fast_scales_matrix`
- **AC-4** Per-extruder scoping of `flush_multiplier_fast` via `extruder_for_tool` (`vector_scope = "extruder"`).
  - With `extruder_count = 2`, `tool_count = 3`, `filament_map = [0, 0, 1]`, `extruder_views[0].flush_multiplier_fast = 1.0`, `extruder_views[1].flush_multiplier_fast = 1.5`, and `3×3` matrix entry `100.0`: in `"Fast"` mode, `purge_volume_for(0, 1) == 100.0` (tool 1 maps to extruder 0) and `purge_volume_for(0, 2) == 150.0` (tool 2 maps to extruder 1).
  - On a single-extruder 2-tool print (`extruder_count = 1`), both tools read extruder 0's `flush_multiplier_fast`.
  - `cargo test -p wipe-tower --test wipe_tower_tdd -- flush_multiplier_fast_indexes_by_extruder`
- **AC-5** `flush_temperatures` placeholder switching (`GCode::update_placeholder_parser_with_variant_params`, `GCode::set_extruder`, `WipeTowerIntegration::append_tcr`).
  - With `tool_count = 2`, `filament_flush_temp = [220, 0]`, `filament_flush_temp_fast = [265, 0]`, `nozzle_temperature_range_high = [240, 250]`, template `"; [flush_temperatures] [flush_temperatures[0]] [flush_temperatures[1]] [filament_flush_temp]"`:
    - `"Default"` and `"Saving"` emit `; 220 220 250 220`.
    - `"Fast"` emits `; 265 265 250 220` (tool 0 switches to `265`, tool 1 falls back from `0` to `250`, raw `[filament_flush_temp]` stays `220`).
  - Verified at `PrintStart`, `FilamentChange`, and `PrintEnd`.
  - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd -- flush_temperatures_fast_mode`
- **AC-6** Default byte-identity & `CONFIG_BLOCK` omission (`GCode::append_full_config`).
  - On a 2-tool `run_slice` through the rebuilt `wipe-tower.wasm` and `machine-gcode-emit.wasm` with default `prime_volume_mode = "Default"`, the emitted `CONFIG_BLOCK` contains none of `prime_volume_mode`, `flush_multiplier_fast`, or `filament_flush_temp_fast`, and the slice output matches baseline default behavior.
  - `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd::fast_purge_keys_omitted_from_config_block`
- **AC-N1** Validation bounds, enum, and scope rejections.
  - `prime_volume_mode = "Turbo"`, `flush_multiplier_fast = -0.1`, `filament_flush_temp_fast = -1`, `filament_flush_temp_fast = 1501`, `tool_config:0:prime_volume_mode = "Fast"`, `tool_config:0:flush_multiplier_fast = 1.5` (denied — must be extruder/global), and `object_config:obj:filament_flush_temp_fast = 260` fail validation naming the key.
  - `extruder_config:1:flush_multiplier_fast = 0.0` and `tool_config:1:filament_flush_temp_fast = 1500` succeed.
  - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p95_fast_purge_bounds`
- **AC-N2** Unknown `prime_volume_mode` rejected by `WipeTower::from_config`. Direct module construction with `prime_volume_mode = ConfigValue::String("Turbo".into())` returns `Err` naming `prime_volume_mode`. `cargo test -p wipe-tower --test wipe_tower_tdd -- invalid_prime_volume_mode_errors`
- **AC-N3** Zero `flush_multiplier_fast` and zero `filament_flush_temp_fast` edge cases. In `"Fast"` mode, `flush_multiplier_fast = 0.0` yields `purge_volume_for == 0.0` (floored by `minimal_purge_for` in `effective_purge_volume`), and `filament_flush_temp_fast = 0` falls back to `nozzle_temperature_range_high` (never emits `0`). Covered in `wipe_tower_tdd` and `machine_gcode_emit_tdd`.

## Verification

Capture every `cargo test` run with `2>&1 | tee target/test-output.log` (AGENTS.md §Test Discipline).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality --report`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (rebuild with `cargo xtask build-guests` after editing `wipe-tower` and `machine-gcode-emit`, then confirm exit `0`)
- `cargo test -p wipe-tower 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test registry_assembly_tdd -- fast_purge_keys_reconcile 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p95_fast_purge_bounds 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd integrated_parity_machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- **Rule 8 live differential** against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (presets from `target/orca-vendor`), executed at `/swarm` closure per `implementation-plan.md` Step 5.

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (adds `prime_volume_mode`, `flush_multiplier_fast`, and `filament_flush_temp_fast` under their owners). Check: `cargo xtask gen-config-docs --check && rg -q 'prime_volume_mode' docs/15_config_keys_reference.md && rg -q 'flush_multiplier_fast' docs/15_config_keys_reference.md && rg -q 'filament_flush_temp_fast' docs/15_config_keys_reference.md`.
- `docs/DEVIATION_LOG.md`: append rows for the recorded divergences above at closure (re-derive next free `DEV-###` IDs via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/72-fast-purge-prime-volume-mode` off `master`.

### Files changed

- `modules/core-modules/wipe-tower/wipe-tower.toml`: declared `prime_volume_mode` (`enum` `["Default", "Saving", "Fast"]`, default `"Default"`, `vector_scope = "none"`, `config_block = false`, `advanced = true`, `WHOLE_PRINT_ONLY`) and `flush_multiplier_fast` (`float`, default `1.2`, `min = 0.0`, `vector_scope = "extruder"`, `config_block = false`, denied scopes `["object", "layer_range", "modifier", "paint_semantic", "tool"]`).
- `modules/core-modules/wipe-tower/src/lib.rs`: added `PrimeVolumeMode`, `DEFAULT_FLUSH_MULTIPLIER_FAST = 1.2`, `SAVING_PRIME_VOLUME_MM3 = 15.0`; reads `prime_volume_mode` (fatal error naming the key on unknown/wrong-typed values) and per-extruder `flush_multiplier_fast` in `WipeTower::from_config`; `purge_volume_for` now selects `Saving` prime fallback `15.0`, `Fast` matrix multiplier via `extruder_for_tool(to_tool)` (falling back to first entry then `1.2`), and leaves `flush_multiplier`, `grab_length` subtraction, flush-into absorption, and `minimal_purge` floor unchanged.
- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: co-declared `prime_volume_mode` identically and declared `filament_flush_temp_fast` (`int`, default `0`, min `0`, max `1500`, `vector_scope = "tool"`, `config_block = false`, `TOOL_CAPABLE`).
- `modules/core-modules/machine-gcode-emit/src/lib.rs`: added `filament_flush_temp_fast` to `TOOL_VECTOR_KEYS`; `build_vector_lookup` now builds derived `flush_temperatures` over `0..tool_count().max(1)`, reading `filament_flush_temp` or `filament_flush_temp_fast` when `prime_volume_mode == "Fast"` with per-tool `0` -> `nozzle_temperature_range_high(t)` fallback; raw `[filament_flush_temp]` and its existing zero fallback are unchanged, and raw `[filament_flush_temp_fast]` / `[i]` resolve through the vector sweep.
- Tests: new `modules/core-modules/wipe-tower/tests/fast_purge_config_schema_tdd.rs` and `modules/core-modules/machine-gcode-emit/tests/fast_purge_config_schema_tdd.rs`; extended `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs` (AC-2/3/4/N2/N3), `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs` (AC-5/N3 + raw fast placeholders), `crates/slicer-config/tests/registry_assembly_tdd.rs::fast_purge_keys_reconcile` (AC-1), `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs::p95_fast_purge_bounds` (AC-N1), and `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs::fast_purge_keys_omitted_from_config_block` (AC-6).
- `docs/15_config_keys_reference.md`: regenerated (`563 module keys, 125 host keys, 32 Orca deviation(s)`).
- `docs/DEVIATION_LOG.md`: appended `DEV-230`..`DEV-233` for the four recorded divergences (IDs re-derived at write time as next free after `DEV-229`).
- Guest WASM rebuilt for `wipe-tower` and `machine-gcode-emit` (all stale guests rebuilt after lockfile sync).

### Implementation notes

- **`flush_multiplier_fast` tool-scope denial (AC-N1 vs AC-1 shorthand):** `wipe-tower.toml` denies `["object", "layer_range", "modifier", "paint_semantic", "tool"]` for `flush_multiplier_fast` (extruder/global only), adding `"tool"` to the spec's four-scope `EXTRUDER_CAPABLE` shorthand so AC-N1's `tool_config:0:flush_multiplier_fast` rejection holds. Recorded as `DEV-232`.
- **Default byte-identity:** all three keys use `config_block = false` (`omit_from_config_block = true`); `run_slice` AC-6 verifies they are absent from `CONFIG_BLOCK` and `prime_volume_mode = "Default"` output is byte-identical to an explicit-default slice.
- **Guest parity:** `integrated_parity_wipe_tower_tdd` and `integrated_parity_machine_gcode_emit_tdd` pass after rebuilding the in-tree guests.

### Verification results (closing tree)

- `cargo xtask gen-config-docs` and `cargo xtask gen-config-docs --check` — exit 0 (`563 module keys, 125 host keys, 32 Orca deviation(s)`); `rg -q` checks for `prime_volume_mode`, `flush_multiplier_fast`, `filament_flush_temp_fast` all match.
- `cargo xtask build-guests --sync-locks` — exit 0 (51 lockfiles synced, 27 root-workspace members skipped).
- `cargo xtask build-guests` — exit 0 (68 guests built); `cargo xtask build-guests --check` — exit 0 (`EXIT_FRESH`).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 243 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`84 package(s) clean`).
- `cargo test -p wipe-tower` — 99 passed across 9 binaries (14 + 13 + 1 + 11 + 1 + 15 + 5 + 32 + 7), 0 failed.
- `cargo test -p machine-gcode-emit` — 82 passed across 11 binaries (5 + 10 + 1 + 2 + 43 + 1 + 2 + 4 + 1 + 3 + 10), 0 failed.
- `cargo test -p slicer-config --test registry_assembly_tdd -- fast_purge_keys_reconcile` — 1 passed, 0 failed.
- `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd::p95_fast_purge_bounds` — 1 passed (113 filtered), 0 failed.
- `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd gcode_header_thumbnail_config_blocks_tdd` — 48 passed (368 filtered), 0 failed.
- `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower_tdd integrated_parity_machine_gcode_emit_tdd` — 2 passed (327 filtered), 0 failed.
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd` — 34 passed (170 filtered), 0 failed.
- `cargo xtask check-deviations` — exit 0 (`105 open`); the generated `docs/07_implementation_status.md` refresh was reverted so this branch does not touch that file.

### Rule 8 live differential against installed OrcaSlicer

- **Installed binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`; all G-code artifacts carry `; generated by OrcaSlicer 2.5.1` (2026-12-28).
- **Oracle checkout:** `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`, HEAD `3e1daccd7c`.
- **Presets:** `target/orca-vendor` materialized via `prepare_orca_vendor.ps1` (`BBL.json` version `02.08.00.16`). Scratch, uncommitted presets added under ignored `target/orca-vendor/BBL/` and registered in the target `BBL.json`: filaments `P72 A` / `P72 B` (`filament_flush_temp` 220/0, `filament_flush_temp_fast` 265/0, `nozzle_temperature_range_high` 240/250), `P72 Z A` / `P72 Z B` (fast flush temp 0/0, range high 240/250), dual scratch machine `P72 Dual 0.4 nozzle` (H2D-derived, `physical_extruder_map = ["0","1"]`, `printer_model = "P72 Dual"`) + `P72 Dual 0.20mm Standard`, and non-BBL Type2 machine `P72 Custom X1C 0.4 nozzle` + `P72 Custom 0.20mm Standard` (`printer_model = "P72 Custom"`).
- **Model:** `target/scratch/orca-diff-69/d6_both_clean.3mf` (synthetic two-cube plate, model_settings extruders 1/2; cube A/B). For all runs the prime tower is `wipe_tower_x=30`, `wipe_tower_y=150`, `prime_tower_width=60`, `wipe_tower_wall_type=rectangle`; Orca uses `--arrange=0 --enable-prime-tower=1 --single-extruder-multi-material=0 --layer-change-gcode=G92 E0` and custom `--change-filament-gcode=CHANGE ; {flush_temperatures[0]} {flush_temperatures[1]} {filament_flush_temp[0]} {filament_flush_temp_fast[0]}`; port uses `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <case>/config.json --output <case>/port.gcode --no-progress-events` with the equivalent `CHANGE ; [flush_temperatures[0]] [flush_temperatures[1]] [filament_flush_temp] [filament_flush_temp_fast]` template.
- **Driver/evidence:** `target/scratch/orca-diff-72/run_diff72.py` and `target/scratch/orca-diff-72/final/results.json` (ignored under `target/`), with per-case `orca_<case>/plate_1.gcode` and `port_<case>/port.gcode`. Tower metrics are positive-E sums over the tower region `x 28..92, y 145..250` multiplied by filament cross-section 2.4053 mm² (mm³), plus max tower-region Y reached; Orca Type1 has a narrower classic tower than the port's 60 mm body, so absolute tower volumes differ while per-engine case deltas compare.
- **Orca command shape:** `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <P72 A;B or P72 Z A;B> --arrange 0 --outputdir <dir> --enable-prime-tower=1 --wipe-tower-x=30 --wipe-tower-y=150 --prime-tower-width=60 --wipe-tower-wall-type=rectangle --layer-change-gcode=G92 E0 --change-filament-gcode=<template> [--single-extruder-multi-material=0|1] [per-case overrides] <model>`.

| Case | Overrides (both sides) | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 Default | matrix `0,200,200,0`, `flush_multiplier=0.3`, mode `Default` | flush placeholders `220 250 220 265`; all 3 fast keys absent from `CONFIG_BLOCK`; `; flush_volumes_matrix = 0,60,60,0`; tower 2923.3 mm³, maxY 156.12 | placeholders `220 250 220 265`; all 3 fast keys absent from `CONFIG_BLOCK`; `; flush_volumes_matrix = 0,200,200,0` (raw, pre-dump scaling deferred); planned purge 60.0 mm³ (`13` rows, depth 7.8 mm); tower 7783.1 mm³, maxY 159.59 | Placeholder + CONFIG_BLOCK omission match; matrix dump and tower geometry diverge (`DEV-169` / Rule 9 append_full_config scaling) |
| D2a Saving no matrix | `prime_volume=45`, matrix zero / absent | placeholders `220 250 220 265`; tower 2174.2 mm³ (vs 2923.3 Default) | placeholders `220 250 220 265`; planned purge 15.0 mm³ (`4` rows, depth 2.4 mm vs Default 45.0 / `10` rows / 6.0 mm); tower 3422.7 mm³ (vs 6329.6 Default) | Both engines lower prime purge to 15 mm³; placeholders unchanged |
| D2b Saving matrix | matrix `0,200,200,0`, `flush_multiplier=0.3` | Type1 placeholders unchanged; tower 2174.2 mm³ (classic Type1 consumes `wipe_volume_ec = 15`); Type2 `SEMM=1` matrix run unchanged at 18321.7 mm³ (Default 18321.7 mm³) | placeholders unchanged; matrix path stays 60.0 mm³ / tower 7783.1 mm³ identical to D1 | Matrix `flush_multiplier` unchanged in both (Type2 matrix branch matches port); Type1 classic tower prime-15 delta is the recorded `DEV-230` single-channel divergence |
| D3a Fast 1.2 | mode `Fast`, `flush_multiplier_fast=1.2` | placeholders `265 250 220 265`; `; flush_volumes_matrix = 0,240,240,0`; tower 2923.3 mm³ / maxY 156.12 unchanged | placeholders `265 250 220 265`; planned purge 240.0 mm³ (`51` rows, depth 30.6 mm); tower 15286.4 mm³, maxY 182.38 | CONFIG_BLOCK matrix scaling matches 200×1.2=240; port also applies it to tower geometry (AC-3); installed Type1 tower wipe geometry ignores `volume_to_purge` (classic `WipeTower::plan_toolchange` uses prime `wipe_volume`) — recorded observation |
| D3b Fast 1.5 | mode `Fast`, `flush_multiplier_fast=1.5` | `; flush_volumes_matrix = 0,300,300,0`; tower unchanged 2923.3 mm³ | planned purge 300.0 mm³ (`63` rows, depth 37.8 mm); tower 18547.9 mm³, maxY 189.59 | Matrix 200×1.5=300 matches; port tower scales, Orca tower body unchanged as D3a |
| D3c Fast no matrix | mode `Fast`, `prime_volume=45`, matrix zero / absent | placeholders `265 250 220 265`; tower 2923.3 mm³ unchanged | planned purge 45.0 mm³ unchanged; tower 6329.6 mm³ identical to D2a Default | Fast scales matrix entries only; prime fallback unchanged in both |
| D4 dual 1.0,1.5 | dual machine / 2 extruders, `filament_map=1,2`, `flush_multiplier_fast=1.0,1.5` | `; flush_volumes_matrix = 0,200,200,0,0,300,300,0` (extruder 0 block ×1.0, extruder 1 block ×1.5); with `1.0,1.0` → `0,200,200,0,0,200,200,0`; single-extruder `1.5` → `0,300,300,0` | dual `filament_map=[1,2]` tool 1 → extruder 1 ×1.5: tower 18547.9 mm³ / maxY 189.59; `[1.0,1.0]` tower 12782.6 mm³ / maxY 176.99; single-extruder scalar 1.5 tower 18547.9 mm³; dual `filament_map=[1,1]` tower 12782.6 mm³ (extruder 0 ×1.0); AC-4 unit test 100→150 mm³ | Per-extruder indexing via `extruder_for_tool` matches Orca's extruder-block matrix scaling and port's live per-map tower delta |
| D5 Fast flush temps | mode `Fast`, `filament_flush_temp_fast` 265/0 (A/B presets) | `265 250 220 265` (`[0]=265`, `[1]` 0→`nozzle_temperature_range_high[1]=250`, raw `filament_flush_temp[0]=220`, raw fast `265`) | `265 250 220 265` (tool 0 fast 265, tool 1 fast 0→250, raw flush temp 220, raw fast 265) at PrintStart / FilamentChange / PrintEnd | Match |
| D6 Fast zero | mode `Fast`, `flush_multiplier_fast=0`, fast flush temps 0/0 (Z presets) | `; flush_volumes_matrix = 0,0,0,0`; placeholders `240 250 220 0` (zero fast temps fall back to range high, never 0); tower 2923.3 mm³ unchanged | planned purge 0.0 mm³ floored to 15.0 mm³ minimal (4 rows); placeholders `240 250 220 0`; tower 3422.7 mm³ identical to D2a Saving 15 mm³ floor | Zero fast multiplier floors at minimal purge; zero fast flush temps fall back to `nozzle_temperature_range_high`; placeholders match |

Live observations beyond the recorded rows:

- **Installed 2.5.1 fast-multiplier tower geometry:** both `Print.cpp::Print::_make_wipe_tower` Type1 (`volume_to_purge *= flush_multiplier_fast.get_at(extruder_id)`) and `GCode.cpp::GCode::append_full_config` (pre-dump matrix scaling) read `flush_multiplier_fast`, but classic Type1 `WipeTower::plan_toolchange` uses `wipe_volume_ec`/`wipe_volume_nc` (prime volume) for tower depth while the Type2 branch multiplies `wipe_volumes` by `flush_multiplier.get_at(0)` rather than `flush_multiplier_fast`. Consequently installed Orca's live tower volume did not change in Fast mode; its observable Fast matrix effect was the scaled `CONFIG_BLOCK` `flush_volumes_matrix` line, while the port applies the fast multiplier to tower purge volume per AC-3. Recorded as a Rule 9 follow-up candidate alongside `append_full_config` pre-dump matrix scaling.
- **Default matrix dump:** even in Default, Orca dumps the matrix already multiplied by `flush_multiplier` (`0,60,60,0` vs raw `0,200,200,0`); port's `CONFIG_BLOCK` stays raw (out-of-scope `append_full_config` pre-dump scaling; Rule 9 candidate).
- **`filament_flush_temp_fast` multi-nozzle indexing:** AC-5 live runs on two single-nozzle tools match (`265 250 220 265`); variant-slot indexing (`fi = get_filament_config_index(idx)`) remains deferred (`DEV-233`).

### Rule 9 deferral candidates (returned unnumbered — orchestrator assigns IDs)

1. Align existing `flush_multiplier` to `vector_scope = "extruder"` and support `E` blocks of `N*N` in `flush_volumes_matrix` (out-of-scope; `DEV-231`, draft returned with ticket 233).
2. `ToolOrdering::reorder_extruders_for_minimum_flush_volume`, `PresetBundle::get_full_flush_matrix`, and `GCode::append_full_config` pre-dump `flush_volumes_matrix` scaling (observed live: Orca dumps `0,60,60,0` Default / `0,240,240,0` Fast vs port raw matrix).
3. Dual-channel `wipe_volume_ec` / `wipe_volume_nc` + `volume_to_purge` tower planning (`WipeTower::plan_toolchange`) and `WipeTowerEstimate::estimate_wipe_tower_footprint` (covers `DEV-230` Saving single-channel divergence and the Type1 classic-tower `wipe_volume` vs `volume_to_purge` split).
4. Multi-nozzle variant-slot indexing (`fi = get_filament_config_index(idx)`) for `filament_flush_temp_fast` (depends on ticket 235 / P97; `DEV-233`).
5. Live tower geometry for `flush_multiplier_fast` beyond CONFIG_BLOCK scaling: installed Orca 2.5.1's Type2 `Print.cpp` branch uses `flush_multiplier.get_at(0)` rather than `flush_multiplier_fast` and classic Type1 ignores `volume_to_purge` for depth; reconcile port AC-3 tower scaling with the upstream Type1/Type2 fast-multiplier read sites once the Type1/Type2 selector packet lands.
