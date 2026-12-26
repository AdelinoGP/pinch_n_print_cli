# Implementation Plan: gcode-output-emitter-modes (`orca-feature-gaps_24`)

## Before Step 1

Re-derive against the tree at implementation time:
- `HOST_RUNTIME_KEYS` in `crates/slicer-ir/src/resolved_config.rs` (confirm none of `exclude_object`, `gcode_comments`, `gcode_label_objects`, `gcode_skip_config_block` already landed).
- `ORCA_CONFIG_PADDING` in `crates/slicer-gcode/src/serialize.rs` (confirm `("reduce_infill_retraction", "0")` is still present).
- `docs/DEVIATION_LOG.md` highest `DEV-###` only if a new deviation row is needed (never quote a frozen ID).

Every step leaves the tree compiling. Write new tests red-first (TDD) with hand-derived expected values citing the oracle function (`docs/22_test_quality.md`). Run every `cargo test` as `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

Note: Steps 2 (`gcode_skip_config_block`) and 4 (`reduce_infill_retraction`) are self-contained and eligible for direct implementation if split out later.

## Step 1: Register host-runtime keys and accessors

- Objective: register `exclude_object`, `gcode_label_objects`, `gcode_comments`, and `gcode_skip_config_block` in `HOST_RUNTIME_KEYS` (zero new typed `ResolvedConfig` fields, preserving `RegionMapIR` postcard layout) with strict bool validation.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs`: add the four `HostRuntimeKey` rows to `HOST_RUNTIME_KEYS` (`field_type: "bool"`, `SCOPE_PRINT`, canonical defaults `false` / `true` / `false` / `false`, `vector_scope: VectorScope::None`) and typed extension accessors matching `ResolvedConfig::belt_config` / `ResolvedConfig::resolution`.
  - `docs/config/host-keys.toml`: mirror all four rows under `[host_runtime]` pointing to `resolved_config.rs::HOST_RUNTIME_KEYS`.
- Tests:
  - `crates/slicer-config/tests/resolved_config_view_tdd.rs`: add `gcode_output_modes_reject_invalid_bools` (AC-N1) and verify canonical defaults resolve through `assemble_registry` → `resolve_scope_stack` → `validate_extension` (`crates/slicer-config`).
  - `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`: extend if required for the new `[host_runtime]` rows.
- Verify:
  - `cargo test -p slicer-config --test resolved_config_view_tdd -- gcode_output_modes 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock 2>&1 | tee target/test-output.log`
  - `cargo check --workspace --all-targets`
- Done when: all four keys resolve at canonical defaults, reject string/word-form booleans, and `RegionMapIR` layout is unchanged.

## Step 2: Implement `gcode_skip_config_block`

- Objective: honor `gcode_skip_config_block` inside `ThumbnailAwareSerializer::serialize_gcode` (`crates/slicer-gcode/src/serialize.rs`).
- Surface:
  - `crates/slicer-gcode/src/serialize.rs`: resolve `gcode_skip_config_block` from `self.raw_config` via `slicer_ir::resolved_config::extract_bool` (default `false`). When `true`, skip calling `serialize_config_block`. Do not touch `ORCA_CONFIG_PADDING`.
- Tests:
  - New `crates/slicer-gcode/tests/gcode_output_modes_tdd.rs`: add `skip_config_block_gate` (AC-6).
- Verify:
  - `cargo test -p slicer-gcode --test gcode_output_modes_tdd -- skip_config_block_gate 2>&1 | tee target/test-output.log`
- Done when: AC-6 passes and default output is byte-identical.

## Step 3: Object runs, labels, firmware markers, and verbose comments

- Objective: implement `exclude_object`, `gcode_label_objects`, and `gcode_comments` in `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`), keyed cleanly on `PrintEntity.region_key.object_id` (by-layer) and packet 58's `;OBJECT:<id>` sentinel (by-object).
- Surface:
  - `crates/slicer-gcode/src/emit.rs`:
    - Private helpers for `pnp_<lowercase-hex>` firmware token encoding, sorted-unique-ID `M486` ordinal assignment, and `\r`/`\n` → `_` comment sanitization.
    - By-layer mode in `emit_instance`: track active `object_id` across `ordered_entities`, emit independent `; OBJECT_START` / `; OBJECT_END` and flavor-specific `EXCLUDE_OBJECT_*` / `M486` markers (none for `Repetier`), emit leading sorted `EXCLUDE_OBJECT_DEFINE` lines for `Klipper`.
    - By-object mode in `emit_gcode_for`: emit enabled start markers/labels immediately **after** `;OBJECT:<id>` so `machine-gcode-emit`'s splice site immediately before `;OBJECT:<id>` is untouched; close at instance end.
    - Verbose diagnostic (`gcode_comments`): emit `; filament: tool=<current_tool> role=<label>` (stripping `;TYPE:` from `orca_type_label`) before each extrusion entity's first nonzero-E move; never alter structural comments.
- Tests:
  - `crates/slicer-gcode/tests/gcode_output_modes_tdd.rs`: add `exclude_object_klipper_runs` (AC-1), `exclude_object_firmware_matrix` (AC-2), `human_object_labels_and_injection_guard` (AC-3), `verbose_extrusion_comments_gate` (AC-5).
  - `crates/slicer-gcode/tests/by_object_emission_tdd.rs`: add `object_markers_follow_by_object_sentinel` (AC-4).
- Verify:
  - `cargo test -p slicer-gcode --test gcode_output_modes_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration -- gcode_flavor_config_block 2>&1 | tee target/test-output.log`
- Done when: AC-1 through AC-5 pass and existing `slicer-gcode` / `machine-gcode-emit` by-object tests stay green.

## Step 4: Wire `reduce_infill_retraction` and delete its padding twin

- Objective: declare and enforce canonical `reduce_infill_retraction` in `com.core.path-optimization-default` (`modules/core-modules/path-optimization-default`), and delete its `ORCA_CONFIG_PADDING` row.
- Surface:
  - `modules/core-modules/path-optimization-default/path-optimization-default.toml`: declare `reduce_infill_retraction` (`bool`, `default = false`). Read `sparse_infill_density` if not already declared (omit `default` if host-owned — S9).
  - `modules/core-modules/path-optimization-default/src/lib.rs`: read `reduce_infill_retraction` in `from_config`; add private `travel_segment_inside_expolygon` using `slicer_ir::point_in_polygon_winding` plus deterministic segment-edge checks (converting ring points via `Point2::to_mm`). In `run_path_optimization`, suppress `Retract`/`ZHop`/`Unretract` only when `reduce_infill_retraction == true`, exact `RegionKey` matches, destination is non-perimeter, `sparse_infill_density > 0.0`, and full segment containment holds inside `PerimeterRegionView::sparse_infill_area()`.
  - `crates/slicer-gcode/src/serialize.rs`: **delete** `("reduce_infill_retraction", "0")` from `ORCA_CONFIG_PADDING`.
- Fallout:
  - Update any existing `path-optimization-default` test asserting unconditional same-region wall retraction suppression to match canonical `reduce_infill_retraction = false` (AGENTS.md §Test Discipline).
  - Rebuild guest WASM (`cargo xtask build-guests`).
- Tests:
  - `modules/core-modules/path-optimization-default/tests/travel_policy_tdd.rs`: add `reduce_infill_retraction` matrix covering `false`, `true`, perimeter destination, `sparse_infill_density == 0`, empty `sparse_infill_area`, escaping segment, and different `RegionKey` (AC-7).
  - `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`: run canary confirming padding/registry disjointness (AC-8) and confirm `support_object_skip_flush` / `filename_format` remain undeclared (AC-N2).
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p path-optimization-default --test travel_policy_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-7, AC-8, and AC-N2 pass and `build-guests --check` exits `0`.

## Step 5: Docs, gates, and Rule 8 live differential

- Objective: regenerate docs, run workspace gates, and record the Rule 8 live differential table against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`.
- Surface:
  - `cargo xtask gen-config-docs` (updates `docs/15_config_keys_reference.md`).
  - Annotate `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`.
- Verify:
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality`
  - `cargo xtask gen-config-docs --check`
  - `cargo xtask build-guests --check` (exit `0`)
  - Execute the Rule 8 differential table in `packet.spec.md` and paste command, binary version, and per-case results into the closure record.
- Done when: all gates exit `0`, every AC passes with non-zero test count, and the Rule 8 differential table is recorded.
