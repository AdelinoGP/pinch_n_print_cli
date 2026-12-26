# Implementation Plan: orca-feature-gaps_69_extruder-nozzle-keys

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Capture every `cargo test` run to `target/test-output.log` (`2>&1 | tee target/test-output.log` / PowerShell `Tee-Object`) per `AGENTS.md` §Test Discipline.

## Step 1: Host schema rows, HRC table, and validation (`slicer-ir`, `slicer-config`)

1. Edit `crates/slicer-ir/src/resolved_config.rs`:
   - Add:
     - `pub const NOZZLE_TYPE_VALUES: &[&str] = &["undefine", "hardened_steel", "stainless_steel", "tungsten_carbide", "brass"];`
     - `pub const NOZZLE_HRC_MIN: i64 = 0;`
     - `pub const NOZZLE_HRC_MAX: i64 = 500;`
     - `pub fn hrc_for_nozzle_type(nozzle_type: &str) -> i64` matching canonical `Print::get_hrc_by_nozzle_type` (`"brass" => 2`, `"stainless_steel" => 20`, `"hardened_steel" => 55`, `"tungsten_carbide" => 85`, `_ => 0`).
   - Append three rows to `HOST_RUNTIME_KEYS`:
     - `nozzle_hrc`: `field_type: "int"`, `scope: SCOPE_PRINTER`, `default: Some("0")`, `meta: HostKeyMeta { min: Some(0.0), max: Some(500.0), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`, `vector_scope: VectorScope::None`.
     - `nozzle_type`: `field_type: "string"`, `scope: SCOPE_PRINTER`, `default: Some("undefine")`, `meta: HostKeyMeta { values: NOZZLE_TYPE_VALUES, wire_type: Some("enum"), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: EXTRUDER_CAPABLE_SCOPES`, `vector_scope: VectorScope::Extruder`.
     - `required_nozzle_HRC`: `field_type: "int"`, `scope: SCOPE_FILAMENT`, `default: Some("0")`, `meta: HostKeyMeta { min: Some(0.0), max: Some(500.0), ..HostKeyMeta::NONE }`, `selector: false`, `denied_scopes: TOOL_CAPABLE_SCOPES`, `vector_scope: VectorScope::Tool`.
   - Update `WHOLE_PRINT_ONLY_HOST_KEYS` (`"nozzle_hrc"`) and `TOOL_CAPABLE_HOST_KEYS` (`"nozzle_type"`, `"required_nozzle_HRC"`) in the in-file test module (`host_declaration_channels_carry_exactly_the_ac1_policies`).
2. Edit `crates/slicer-config/src/resolution.rs`:
   - Add `ResolutionError::InvalidNozzleType { scope: ConfigScope, value: String }` and `ResolutionError::InvalidNozzleHrc { key: String, scope: ConfigScope, value: i64 }` (with `Display` arms).
   - Add `pub fn validate_nozzle_hrc_keys(scoped: &ScopedConfig) -> Result<(), ResolutionError>`: check every authored `nozzle_type` against `NOZZLE_TYPE_VALUES` and every authored `nozzle_hrc` / `required_nozzle_HRC` against `NOZZLE_HRC_MIN..=NOZZLE_HRC_MAX` across `Global`, `Extruder(e)`, and `Tool(f)` deltas (note: `ConfigIngestor` does not enforce `HostKeyMeta.min`/`max` or `HostKeyMeta.values`).
3. Update `HOST_RUNTIME_KEYS` roster/eligibility pins and add config tests:
   - `crates/slicer-config/tests/registry_census_tdd.rs` (re-derive the expected `HOST_RUNTIME_KEYS.len()` from disk at edit time).
   - `crates/slicer-config/tests/scope_eligibility_tdd.rs` (add `"nozzle_hrc"` to `AC1_WHOLE_PRINT_ONLY`, `"nozzle_type"` and `"required_nozzle_HRC"` to `AC1_TOOL_CAPABLE`).
   - Add `nozzle_hrc_trio_explodes_per_scope` to `crates/slicer-config/tests/typed_scope_ingestion_tdd.rs` (AC-1).
   - Add `invalid_nozzle_hrc_is_fatal` and `invalid_nozzle_type_is_fatal` to `crates/slicer-config/tests/scope_resolution_tdd.rs` (AC-N1, AC-N2).
4. Verify:
   - `cargo test -p slicer-ir --lib -- resolved_config 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd 2>&1 | tee target/test-output.log`

## Step 2: `SliceWarning` progress-event contract (`slicer-runtime/src/progress_events.rs`, `docs/09_progress_events.md`)

1. Edit `crates/slicer-runtime/src/progress_events.rs`:
   - Bump `PROGRESS_EVENT_SCHEMA_VERSION` and `PROGRESS_EVENT_SCHEMA_VERSION_INSTRUMENTED` from `"1.5.0"` to `"1.6.0"`, adding the `1.6.0` history note.
   - Add `pub const NOZZLE_HRC_CHECKER_MSG: &str = "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc";` and `pub const NOZZLE_HRC_CHECKER_CODE: &str = "1000C002";`.
   - Add `pub struct SliceWarning { pub level: u8, pub error_code: String, pub msg: String, pub params: Vec<String> }`.
   - Add `ProgressEventType::SliceWarning` (serialized as `"slice_warning"`).
   - Add `#[serde(skip_serializing_if = "Option::is_none")] pub warning: Option<SliceWarning>` to `ProgressEvent` (initialize to `None` in all existing constructors).
   - Add `ProgressEvent::slice_warning(slice_id: String, timestamp_ms: u64, warning: SliceWarning) -> Self` (`phase: Some(ProgressPhase::Postpass)`, `status: ProgressStatus::Ok`, `error: None`).
   - Confirm `SliceEventCollector::record` does not touch `fatal_error_count`, `non_fatal_error_count`, or `degraded` when `event.error` is `None`.
2. Update pinned schema-version assertions from `"1.5.0"` to `"1.6.0"` in:
   - `crates/slicer-runtime/tests/integration/progress_events_tdd.rs` (plus a new test for `slice_warning` shape and non-degraded collector semantics covering AC-5).
   - `crates/slicer-runtime/tests/unit/cancel_flag_tdd.rs` (`progress_event_cancelled_serializes_with_required_fields`).
3. Update `docs/09_progress_events.md` (Required Field Matrix row, Schema Version Cadence `1.6.0` row, and Event Schema example).
4. Verify:
   - `cargo test -p slicer-runtime --test unit -- cancel_flag_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- progress_events_tdd 2>&1 | tee target/test-output.log`

## Step 3: Canonical `NOZZLE_HRC_CHECKER` evaluator & `run_slice` wiring (`slicer-runtime/src/run.rs`)

1. Edit `crates/slicer-runtime/src/run.rs`:
   - Add `pub slice_warnings: Vec<SliceWarning>` to `SliceOutcome`.
   - Call `slicer_config::resolution::validate_nozzle_hrc_keys(&scoped_config).map_err(|e| SliceRunError::config_resolution(format!("{e}")))?;` in `run_slice_shared` right alongside `validate_support_layer_heights`.
   - Define `pub struct NozzleHrcInputs { pub global_nozzle_hrc: i64, pub extruder_types: BTreeMap<u32, String>, pub tool_required_hrc: BTreeMap<u32, i64>, pub filament_map: Vec<u32>, pub extruder_count: u32 }` and capture it alongside `stats_tool_diameters` before `default_resolved_config` / `per_tool_configs_map` move into `PipelineConfig`.
   - Implement `pub fn evaluate_nozzle_hrc_warnings(used_tools: &[u32], inputs: &NozzleHrcInputs) -> Vec<SliceWarning>` matching canonical `GCodeProcessor::update_slice_warnings` (`nozzle_hrc > 0` overrides `nozzle_type`, strict `<`, skip when `extruder_hrc == 0`, sorted ascending unique `used_tools`, emit one `SliceWarning` when `!params.is_empty()`).
   - Inside `run_slice_shared` after computing `estimate` from `final_ir`:
     - Build `used_tools: Vec<u32>` from `estimate.filament_length_mm` entries where `*len > 0.0` (already sorted ascending by `BTreeMap`).
     - Call `let slice_warnings = evaluate_nozzle_hrc_warnings(&used_tools, &nozzle_hrc_inputs);`.
     - For each warning in `&slice_warnings`, emit `ProgressEvent::slice_warning(...)` to `channel.sink` (strictly before `emit_end_of_slice_events`, leaving its public signature unchanged) and print `warning: [{}] {} (filaments: {})` to stderr.
     - Store `slice_warnings` on the returned `SliceOutcome`.
2. Add unit tests in `crates/slicer-runtime/src/run.rs` covering AC-2, AC-3, and AC-4 (all 5 hardness values, exact-equality boundaries, zero-hardness skip, scalar `nozzle_hrc` raising and lowering, multi-extruder `filament_map` routing, and unused-tool exclusion).
3. Verify:
   - `cargo test -p slicer-runtime --lib -- nozzle_hrc 2>&1 | tee target/test-output.log`

## Step 4: Host-keys doc lock, end-to-end test, and full gates

1. Edit `docs/config/host-keys.toml` (add `nozzle_hrc`, `nozzle_type`, and `required_nozzle_HRC` under `[host_runtime]`) and update `host_runtime_keys_match_constants` in `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs` if needed.
2. Add `nozzle_hrc_warning_end_to_end` to `crates/slicer-runtime/tests/integration/two_tier_tool_identity_run_path_tdd.rs` (AC-6: warning emitted on `brass` + `required_nozzle_HRC = 50`, `degraded == false`, `CONFIG_BLOCK` carries `nozzle_type` and `required_nozzle_HRC`, non-`CONFIG_BLOCK` G-code bytes unchanged vs default unchecked slice, and default slice emits zero warnings).
3. Regenerate docs and run all gates:
   - `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality --report`
   - `cargo test -p slicer-ir --lib -- resolved_config 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test typed_scope_ingestion_tdd --test scope_resolution_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --lib -- nozzle_hrc 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd cancel_flag_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test integration -- progress_events_tdd two_tier_tool_identity_run_path_tdd 2>&1 | tee target/test-output.log`

## Step 5: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure (not during packet authoring) using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Record the exact command, OrcaSlicer version, synthetic model(s), and per-case port-vs-Orca table in the packet closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | Default preset (`nozzle_hrc=0`, `nozzle_type=undefine`, `required_nozzle_HRC=0`) | Zero `NOZZLE_HRC_CHECKER` warnings; G-code baseline |
| D2 | `--nozzle-type brass --required-nozzle-HRC 50` | Non-fatal warning `1000C002` emitted; non-`CONFIG_BLOCK` G-code identical to D1 |
| D3 | `--nozzle-type stainless_steel --required-nozzle-HRC 20` vs `21` | No warning at exact equality (`20`), warning at `21` |
| D4 | `--nozzle-type brass --nozzle-hrc 55 --required-nozzle-HRC 50` | Scalar `nozzle_hrc` suppresses warning |
| D5 | `--nozzle-type hardened_steel --nozzle-hrc 20 --required-nozzle-HRC 50` | Scalar `nozzle_hrc` lowers effective hardness and triggers warning |
| D6 | 2-extruder preset (`brass,hardened_steel`), `required_nozzle_HRC=50,50`, both tools used vs only tool 1 used | Warning names only tool `0` when both used; zero warnings when only tool 1 used |
| D7 | `--nozzle-type E3D` | Record whether installed binary accepts or rejects `"E3D"` (resolves the `PrintConfig.cpp` vs `nozzle_info.json` oracle discrepancy) |
