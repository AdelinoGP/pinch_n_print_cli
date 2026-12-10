# Implementation Plan: infill-angle-and-multiline-keys (`_11(b)`)

**Preconditions.**
- Packets `orca-feature-gaps_12_infill-pattern-holder-mapping` and `orca-feature-gaps_13_infill-pattern-specific-keys` must be `implemented` before Step 1. Re-verify every symbol `packet.spec.md` attributes to them (`fill_lines::{fill_surface_by_multilines, make_fill_lines, LinesParams}`, the five new module crates and their test files, and the `integrated_parity_*` tests) against the implemented code.
- Packet 14 (`orca-feature-gaps_14_top-bottom-surface-keys`) consumes both keys this packet declares. Five of its six surface fillers ship their own alignment reads (`concentric-infill` has no direction); nothing in this plan edits packet 14, and packet 14 does not gate this packet's closure.
- Steps 2–5 do not depend on 12/13 and may land first.

**Discipline.**
- Every step leaves the tree compiling and its Verify green.
- Write tests first (red, then green). Each test comment derives its expected numbers from the cited oracle function.
- Every `cargo test` tees to `target/test-output.log` and is guarded with `rg 'test result: ok\. [1-9]'`.
- `slicer-ir`, `slicer-core`, `slicer-sdk` and module edits stale every guest. Run `cargo xtask build-guests --check; echo "exit=$?"` and rebuild before reading any guest, e2e or parity failure.

## Step 1: `multiline_fill` and `remove_overlapped` kernels

- Objective: port the two canonical helpers and make packet 13's multiline line generator call `multiline_fill`.
- Surface:
  - `crates/slicer-core/src/fill_lines.rs`:
    - add `pub fn multiline_fill(polylines: &mut Vec<Vec<Point2>>, multiline: u32, spacing_mm: f64)` per `packet.spec.md` § `multiline_fill`. Use `clipper2_rust`'s `ClipperOffset` (vendored, ungated; `crates/slicer-core/Cargo.toml` already depends on `clipper2-rust`): miter limit `2.0`, default arc tolerance, `JoinType::Round`, `EndType::Round`, one `add_paths`, one `execute` per non-zero offset, and the offset converted mm → units as `f64` (no rounding of the delta);
    - add `pub fn remove_overlapped(polylines: &mut Vec<Vec<Point2>>, line_width_units: i64)` per § `remove_overlapped`;
    - in `fill_surface_by_multilines`, call `multiline_fill(&mut lines, multiline, units_to_mm(spacing_units) as f64)` after the sweep loop and before the `−0.5·spacing` contraction clip. That call is the **single** insertion point: `multiline_fill` runs exactly once per line set, inside the generator. If packet 13 already ships the call (its `[FWD]` says it does), keep it and do not add a second — assert `rg -n 'multiline_fill\(' crates/slicer-core/src/fill_lines.rs` shows the definition plus exactly one call. No module may call `multiline_fill` on lines returned by `fill_surface_by_multilines`; the lateral modules add only `remove_overlapped`, so the two cannot double-apply.
  - Keep both functions outside `host-algos`.
  - Add the OrcaSlicer porting header line for `FillBase.cpp::multiline_fill` and `FillRectilinear.cpp::remove_overlapped` to the file's existing header (`docs/ORCASLICER_ATTRIBUTION.md`).
- New contract: the two signatures above, which other crates consume.
- Fallout: none to callers. `multiline = 1` is the identity, so packet 12/13 kernel tests keep their expected values.
- Verify:
  - `mkdir -p target && cargo test -p slicer-core --lib fill_lines 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` (AC-1, AC-2, AC-3)
  - `cargo test -p slicer-core --features host-algos --no-fail-fast 2>&1 | tee target/test-output.log`. Its binary count must equal the pre-step run.
- Done when: AC-1–AC-3 pass and packet 12/13's `fill_lines` tests are unchanged and green.

## Step 2: Host keys, accessors and SDK readers

- Objective: register `align_infill_direction_to_model` and `model_rotation_deg` as `HOST_RUNTIME_KEYS` extensions, and give modules per-region bool/int readers.
- Surface:
  - `crates/slicer-ir/src/resolved_config.rs`:
    - add `pub const MODEL_ROTATION_DENIED_SCOPES: &[&str] = &["layer_range", "modifier", "paint_semantic", "tool"];`, beside `TOOL_CAPABLE_SCOPES`;
    - append two `HostRuntimeKey` rows at the **end** of `HOST_RUNTIME_KEYS`, exactly as `packet.spec.md` § Publication specifies. `align_infill_direction_to_model`: `"bool"`, `SCOPE_PRINT`, `default: Some("false")`, `denied_scopes: &[]`. `model_rotation_deg`: `"float"`, `SCOPE_PRINT`, **`default: None`** (unseeded; the wire renders `"default": null`), `MODEL_ROTATION_DENIED_SCOPES`, `HostKeyMeta { omit_from_config_block: true, group: Some("Infill"), advanced: true, .. }` with a description stating that it is host-published and that an authored value is overwritten;
    - add `ResolvedConfig::align_infill_direction_to_model(&self) -> bool` and `ResolvedConfig::model_rotation_deg(&self) -> f64`. Both read `extensions`, modelled on `ResolvedConfig::resolution`, and fall back to `false` / `0.0`.
  - `crates/slicer-sdk/src/config_resolution.rs`: add `pub fn resolve_bool(region: &SliceRegionView, key: &str, fallback: bool) -> bool` (`ConfigValue::Bool`; `Int` 0/1) and `pub fn resolve_int(region: &SliceRegionView, key: &str, fallback: i64) -> i64` (`ConfigValue::Int`), in the style of `resolve_float`.
  - `docs/config/host-keys.toml`: one row per key in `[host_runtime]`. `align_infill_direction_to_model = { default = false, ... }`; `model_rotation_deg = { default = 0.0, ... }` where `0.0` is the **effective** fallback, because `xtask/src/gen_config_docs.rs` `host_table_rows` errors on a `[host_runtime]` row with no `default`, and `infer_type` maps an integer `0` to `int` — the decimal keeps the generated doc-15 type `float`. The note says the registry row is unseeded and the host publishes per object.
  - New `crates/slicer-config/tests/model_alignment_keys_registry_tdd.rs` (standalone binary; `slicer-config` uses Cargo autotests): AC-10's registry bullets. AC-N1 and the `ModuleDefaultForHostKey` assertion are added in Step 9, once the manifests declare the keys.
- New contract:

  ```rust
  pub const MODEL_ROTATION_DENIED_SCOPES: &[&str];
  impl ResolvedConfig {
      pub fn align_infill_direction_to_model(&self) -> bool;
      pub fn model_rotation_deg(&self) -> f64;
  }
  pub fn resolve_bool(region: &SliceRegionView, key: &str, fallback: bool) -> bool;
  pub fn resolve_int(region: &SliceRegionView, key: &str, fallback: i64) -> i64;
  ```

- Fallout:
  - The `HOST_RUNTIME_KEYS.len()` pin and the ordered key list in `crates/slicer-config/tests/registry_census_tdd.rs`: `host_runtime_rows_are_exact` (`56 → 58`) and `host_runtime_step_2a_rows_are_registered_with_option_defaults`, whose expected sequence gains `"align_infill_direction_to_model"` then `"model_rotation_deg"` at the end. Append the rows so the index-addressed rows keep their indices.
  - The `omit_from_config_block` roster pin: `crates/slicer-ir/src/resolved_config.rs` `mod tests` `omit_from_config_block_is_marked_on_exactly_the_five_keys`. Its sorted expected array gains `"model_rotation_deg"` between `"mmu_segmented_region_max_width"` and `"silent_mode"`, and the assertion message's count phrase follows. (The function name's `five` already disagreed with its six-entry list; leave the name alone in this packet.)
  - Re-derive every other enumeration with `rg -n 'HOST_RUNTIME_KEYS' crates --glob '*.rs'`. This includes the drift tests inside `crates/slicer-ir/src/resolved_config.rs` `mod tests` and `crates/slicer-scheduler/src/manifest.rs`.
  - Struct literals: none, because `ResolvedConfig` gains no field.
- Verify:
  - `cargo test -p slicer-config --test model_alignment_keys_registry_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-config --test registry_census_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-runtime --test unit host_keys_doc_lock 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-ir --lib resolved_config 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: the registry reports both rows with the specified shape, and the census and doc lock are green.

## Step 3: Retain the build-item rotation in model-io

- Objective: record canonical's PrintObject Z rotation on each loaded object without moving any geometry.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs` `ObjectMesh`: add `#[serde(default)] pub model_rotation_z_deg: f64`, with a doc comment stating:
    - it is a record of a transform already baked into the vertices and is never re-applied;
    - the canonical source is `PrintObject::trafo()` = the ModelInstance transform;
    - the third-party rule.
    `CURRENT_MESH_IR_SCHEMA_VERSION` goes **1.2.0 → 1.3.0** (same edit site), with its doc comment extended to name the additive field. The field is serialized, so it changes the MeshIR wire format: this is the additive semver-minor the section already uses (1.1.0 → 1.2.0). Do not cite the `world_z_extent` no-bump precedent as "not serialized": that field carries `#[serde(skip_deserializing, default)]`, which skips only the **deserialize** direction — it is still written on serialize — and it skipped its bump only because MeshIR v1.0.0 had not been released yet (its own doc comment). Say "written on serialize, ignored on deserialize" wherever the distinction is needed, never "never serialized".
  - `crates/slicer-model-io/src/loader.rs`:
    - `assemble_object` sets `model_rotation_z_deg: 0.0`.
    - `parse_3mf_model_xml` records root-model `<metadata name="Application">`, `<metadata name="OrcaSlicer">` and `<metadata name="orca_published">`, and evaluates the producer test once.
    - For each `ParsedBuildItem` it computes `atan2(item_transform[1], item_transform[0]).to_degrees()` from `item.transform.unwrap_or_else(identity_3mf_transform)`. It **must not** use the component-composed `comp_transform` / `effective_transform` inside `resolve_object`. The result is `0.0` when the producer test fails.
    - Extend `ThreeMfPart` with a fifth element `f64`. The `build_items.is_empty()` branch yields `0.0`.
    - The `load_model` 3MF branch writes it into the `assemble_object` result.
  - New `crates/slicer-model-io/tests/model_rotation_tdd.rs` (auto-discovered): AC-9.
- Fallout:
  - Every exhaustive `ObjectMesh { … }` literal (no top-level `..` rest). Measured with a scan of the tree at authoring: **25 literals in 21 files**. Re-derive before editing; a literal that gained a `..Default::default()` since then drops off, and a new one joins:
    - `src/` trees, production sites plus `crates/slicer-runtime/src/run.rs`'s `mod tests`: `crates/slicer-helpers/src/import/step.rs` (the STEP importer's inline literal), `crates/slicer-ir/src/belt.rs`, `crates/slicer-model-io/src/loader.rs` (two sites: `make_object` and the 3MF branch), `crates/slicer-runtime/src/run.rs`, `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`;
    - tests and test support: `crates/slicer-helpers/tests/decimate_tdd.rs`, `crates/slicer-helpers/tests/repair_tdd.rs`, `crates/slicer-ir/src/belt/tests.rs`, `crates/slicer-model-io/tests/common/mod.rs` (the shared `object_mesh_base`, already carrying an `// exhaustive:` waiver — route the field there deliberately), `crates/slicer-runtime/tests/e2e/lightning_migration_tdd.rs`, `crates/slicer-runtime/tests/e2e/preparation_runtime_lifecycle_tdd.rs`, `crates/slicer-runtime/tests/executor/finalization_live_tdd.rs`, `crates/slicer-runtime/tests/integration/automatic_value_expansion_tdd.rs`, `crates/slicer-runtime/tests/integration/region_mapping_paint_semantic_tdd.rs`, `crates/slicer-runtime/tests/integration/region_map_cap_overflow_tdd.rs`, `crates/slicer-runtime/tests/integration/scope_resolution_module_tdd.rs`, `crates/slicer-runtime/tests/unit/blackboard_support_geometry_slot_tdd.rs`, `crates/slicer-runtime/tests/unit/bridge_detector_tdd.rs`, `crates/slicer-runtime/tests/unit/sequential_print_clearance_tdd.rs`, `crates/slicer-runtime/tests/unit/tool_ordering_tdd.rs`, `crates/slicer-runtime/tests/unit/transformed_model_world_z_tdd.rs`.

    Production literals get `model_rotation_z_deg: 0.0`; test literals get `..Default::default()` (`ObjectMesh` derives `Default`) or the explicit field. `cargo check --workspace --all-targets` finds every one the scan missed (it also compiles benches and test targets), and `cargo xtask check-literals` judges the test-side struct-literal rule.
  - The MeshIR version bump: `crates/slicer-ir/tests/ir_tests.rs` `typed_modifier_kind_mesh_ir_minor_contract` (its `pre_activation_mesh_version` becomes 1.2.0, so the "+1 minor" relation still holds) and `crates/slicer-runtime/tests/e2e/cube_4color_modifier_part_e2e_tdd.rs` `modifier_part_excluded_from_solid_mesh` (replace the `1.2.0` literal with `CURRENT_MESH_IR_SCHEMA_VERSION`).
  - `docs/02_ir_schemas.md` § IR 0 (Step 10).
  - Every guest goes stale.
- Verify:
  - `cargo test -p slicer-model-io --test model_rotation_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-model-io 2>&1 | tee target/test-output.log` (no expected-value change in any existing loader test)
  - `cargo test -p slicer-ir --test ir_tests typed_modifier_kind_mesh_ir_minor_contract 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-runtime --test e2e modifier_part_excluded_from_solid_mesh 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo check --workspace --all-targets`; `cargo xtask check-literals`
- Done when: AC-9 passes and every existing `slicer-model-io` test is unchanged and green.

## Step 4: Publish `model_rotation_deg` per object

- Objective: make the recorded rotation reach every region's resolved config through `ConfigScope::Object`.
- Surface: `crates/slicer-runtime/src/run.rs`.
  - Add the private `fn publish_model_rotation(scoped: &mut ScopedConfig, mesh: &MeshIR) -> Vec<ConfigScope>` per `packet.spec.md` § Publication:
    - for every object, `scoped.deltas.entry(ConfigScope::Object(object.id.clone())).or_default().values.insert(ConfigKey::from("model_rotation_deg"), ConfigValue::Float(object.model_rotation_z_deg))`. Never index `deltas` — it panics on an object with no authored delta;
    - return one `ConfigScope` per shadowed authored statement: `Global` first when the global delta stated the key, then each object delta that stated it.
  - Call it right after both `ingestion_warnings.extend(merge_model_scopes(…))` sites (in `run_slice_shared` and `prepare_prepass_context`) and before `resolve_runtime_scopes`, logging `log::warn!` once per returned scope.
  - Add a `mod tests` case `publish_model_rotation_overwrites_and_is_ungated` (AC-10, publication bullets), modelled on `model_object_strings_are_typed_before_production_resolution`: it asserts the resolved per-object values and the exact returned `Vec<ConfigScope>` for the shadowed fixture plus the empty vector for a clean fixture. The returned vector is the only observable; the log emission is not asserted by the test.
- Fallout: none. `merge_model_scopes` is untouched, so its "must not manufacture defaults" assertion holds.
- Verify: `cargo test -p slicer-runtime --lib publish_model_rotation 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: AC-10's publication bullets pass. The warn wiring is a **structural** check only, since no test can observe a log record: `rg 'publish_model_rotation\s*\(' crates/slicer-runtime/src --glob '!**/tests/**'` finds two non-test call sites and `rg 'for scope in publish_model_rotation' crates/slicer-runtime/src --glob '!**/tests/**'` finds their two loops, each logging one `log::warn!` per iterated scope. Record it as source inspection, not as a passing assertion.

## Step 5: Host internal-bridge override alignment

- Objective: canonical `PrintObject::bridge_over_infill`'s absolute `internal_bridge_angle` arm adds the model rotation.
- Surface: `crates/slicer-runtime/src/slice_postprocess_prepass.rs`, in the internal-bridge timeline loop that resolves `internal_bridge_angle` with `ext_float`.
  - Read `resolved.map_or(false, ResolvedConfig::align_infill_direction_to_model)` and `resolved.map_or(0.0, ResolvedConfig::model_rotation_deg)` once per region.
  - After `compute_internal_bridge_layer` returns, when the raw `internal_bridge_angle > 0.0` and alignment is on, add `model_rotation_deg as f32` to every angle of that result's `angles` before they are committed to `internal_bridge_angles_deg`.
  - Do not change `slicer_core::algos::bridge_over_infill::{determine_bridging_angle, internal_bridge_angles}`.
- New test: `crates/slicer-runtime/tests/integration/internal_bridge_angle_alignment_tdd.rs`. Register it with a `mod internal_bridge_angle_alignment_tdd;` line in `crates/slicer-runtime/tests/integration/main.rs` (README gotcha 4). Reuse the internal-bridge fixture builder of `extra_bridge_layer_emission_semantics.rs`; copy it, or lift it into `tests/common` if both need it. Covers AC-13.
- Verify: `cargo test -p slicer-runtime --test integration internal_bridge_angle_alignment 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, then `cargo test -p slicer-runtime --test integration extra_bridge_layer 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` (unchanged).
- Done when: AC-13 passes and the existing internal-bridge tests are unchanged.

## Step 6: `infill-linker` multiline short-arc skip

- Objective: port canonical `connect_infill`'s multiline `continue` for the sparse bucket.
- Surface:
  - `modules/core-modules/infill-linker/src/connect.rs`:
    - add `pub multiline_min_arc_mm: f32` to `AnchorParams`. Constructors (`solid()` and the config path) set `0.0`;
    - in `connect_infill`, skip any candidate with `candidate.distance < mm_to_units(multiline_min_arc_mm) as f64` when the field is `> 0`, before the splice.
  - `modules/core-modules/infill-linker/src/orchestrate.rs`:
    - read `fill_multiline` per region next to `sparse_infill_density`, from the same bound view: `view.config().map(|c| c.require_int("fill_multiline")).transpose().map_err(|e| e.to_string())?.unwrap_or(1)`. The manifest declares the key with a default, so a bound view always holds it; the `unwrap_or(1)` is the no-config case, exactly as `sparse_infill_density`'s fallback works;
    - for the **sparse** bucket only, after `AnchorParams::from_config(...)` returns, set `sparse_anchor.multiline_min_arc_mm = if n > 1 { n as f32 * anchor_base_mm } else { 0.0 }`. The `n > 1` arm reproduces canonical's `params.multiline > 1 &&` guard, so at `N = 1` the threshold is `0.0` and every connection survives, including an arc shorter than `s`; `N·anchor_base_mm` without that arm would set `s` at `N = 1` and drop connections canonical keeps. `RegionRecord::anchor_base_mm` is already `line_width_to_spacing(line_width, layer_height)` (`slicer_core::flow::line_width_to_spacing`, computed in the same loop), so no second spacing derivation and no `layer_height` re-read is needed; the record does not carry `layer_height`. If `RegionRecord` also needs to retain N, store the resolved integer on it; the anchor field itself is enough for `anchor()`'s `PathBucket::Sparse` arm;
    - the solid bucket keeps `0.0`: `AnchorParams::solid()` sets it (and ignores N).
  - `modules/core-modules/infill-linker/infill-linker.toml`: the `[config.schema.fill_multiline]` table (`type = "int"`, `default = 1`, `min = 1`, `max = 10`, `display = "Fill Multiline"`, `group = "Infill"`, and a description naming the short-arc skip). The six other declarers repeat this table byte-for-byte.
  - Tests: AC-8 in `modules/core-modules/infill-linker/tests/connect_tdd.rs` (the three direct threshold cases at `multiline_min_arc_mm = 0`, `2·0.4070796`), plus the derived-threshold cases through `orchestrate_infill` in `orchestrate_tdd.rs`: `fill_multiline = 1` must connect a 0.3 mm sub-`s` arc (the case that fails if `multiline_min_arc_mm` is `N·anchor_base_mm` unconditionally), `fill_multiline = 2` must skip it and the 0.6 mm arc and connect 0.85 mm, and `fill_multiline = 2` with the paths in the solid bucket must connect all three.
- Fallout:
  - Every `AnchorParams { … }` literal (`rg -n 'AnchorParams \{' modules crates`); production literals stay exhaustive. Test literals can use `..AnchorParams::solid()` (all fields are `pub`), and `connect_tdd.rs`'s existing literals need the new field.
  - `property_tests.rs` equality helpers, if they compare `AnchorParams`.
  - The linker guest goes stale.
- Verify: `cargo test -p infill-linker 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: AC-8 passes and every existing linker test is unchanged.

## Step 7: `rectilinear-infill` and `gyroid-infill` — both keys

- Objective: wire `fill_multiline` and the alignment into the two in-tree pattern holders.
- Surface:
  - Manifests `modules/core-modules/{rectilinear-infill/rectilinear-infill.toml, gyroid-infill/gyroid-infill.toml}`:
    - `fill_multiline` (the Step 6 table, byte-identical);
    - reader tables for `align_infill_direction_to_model` (`type = "bool"`) and `model_rotation_deg` (`type = "float"`), each with **no `default`** (S9), `group = "Infill"`, and a description naming the consumer.
  - `RectilinearInfill::from_config` / `run_infill` (`modules/core-modules/rectilinear-infill/src/lib.rs`):
    - read the global fallbacks in `from_config`;
    - per region, compute `angle_deg` per `packet.spec.md` § Angle composition, and derive `std_cos_a` / `std_sin_a` from it for the sparse, top, bottom and internal-solid emits. The bridge groups keep their host angles;
    - for the sparse role with `N > 1 && !(region_density > 0.9999)`, call `slicer_core::fill_lines::fill_surface_by_multilines` (spacing `mm_to_units(line_width_to_spacing(sparse width, layer height))`, reference = the packet 12/13 object-bbox centre from `slicer_sdk::host::object_bounds`, sweep `[(0.0, 0)]`) and emit its polylines as raw `SparseInfill` paths. `!(region_density > 0.9999)` is canonical `!params.full_infill()` (`FillBase.hpp`: `density > 0.9999f`), so `region_density == 0.9999` takes the multiline branch;
    - `N == 1` keeps `scan_expolygon`.
  - `GyroidInfill::run_infill` / `fill_expolygon` (`modules/core-modules/gyroid-infill/src/lib.rs`):
    - the per-region `angle_deg` applies to every non-bridge role. The bridge roles keep `self.base_angle`;
    - for the sparse role only, divide `density_adjusted` by N and call `multiline_fill(&mut waves, N, line_width_to_spacing(sparse_width, layer_height))` before the region clip.
  - Tests: AC-4 and the rectilinear half of AC-11 in `rectilinear_raw_emit_tdd.rs`; AC-5 and the gyroid half of AC-11 in `gyroid_infill_tdd.rs`. Test region configs use the SDK `SliceRegionViewBuilder` config path the existing tests use. The sparse role's reference point comes from `slicer_sdk::host::object_bounds`, so every test that reaches the multiline branch installs `MockHost::new().with_object_bounds(BoundingBox3 { min: Point3 { x: 0.0, y: 0.0, z: 0.0 }, max: Point3 { x: 20.0, y: 20.0, z: 1.0 } }).install()` and calls `MockHost::uninstall()` at the end; without it the module fails with its `object_bounds` fatal error instead of emitting.
- Fallout:
  - Module config-struct test literals (`cargo xtask check-literals`).
  - Each module's `from_config_defaults`-style unit test field maps (`modules/core-modules/rectilinear-infill/src/lib.rs` `mod tests` inserts every required key) need the three keys.
  - Both guests go stale.
- Verify:
  - `cargo test -p rectilinear-infill 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p gyroid-infill 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
- Done when: AC-4, AC-5 and AC-11 pass, and every pre-existing test in both crates is unchanged.

## Step 8: `lightning-infill` multiline

- Objective: canonical lightning radius scaling and outline emission.
- Surface:
  - `modules/core-modules/lightning-infill/lightning-infill.toml`: the `fill_multiline` table.
  - `modules/core-modules/lightning-infill/src/planning_input.rs` `PlannerScalars`: add `fill_multiline: i64` to `read` (`view.require_int("fill_multiline")?`) and to `agree_with` (`disagreement("fill_multiline")`).
  - `modules/core-modules/lightning-infill/src/planning_input.rs` `build_planner_inputs`: `ResolvedConfig` has no typed `fill_multiline` field, so N travels in the extension carrier — the final `Ok((layers, ResolvedConfig { … }))` inserts `ConfigValue::Int(scalars.fill_multiline)` under `"fill_multiline"` into the config's `extensions` (the empty-preparation branch leaves the map empty, and the kernel defaults to 1).
  - `modules/core-modules/lightning-infill/src/kernel/mod.rs` `generate_lightning_trees`:
    - read N back from `config.extensions`, not from a typed field: `match config.extensions.get("fill_multiline") { Some(ConfigValue::Int(value)) => u32::try_from(*value).unwrap_or(1).max(1), _ => 1 }`;
    - pass that N as `Generator::new`'s `n_multiline` argument, replacing the literal `1` in the call at `generate_lightning_trees`'s per-region loop. The parameter is `i64` (`modules/core-modules/lightning-infill/src/kernel/generator.rs` `Generator::new`) and N is the `u32` read above, so write `i64::from(N)`, not `N as i64`;
    - apply `slicer_core::fill_lines::multiline_fill(&mut polylines, N, spacing_mm)` to the committed polylines before the `clip_polylines(&polylines, &inset)` call.
  - Tests in `src/kernel/tests.rs` (AC-6), plus the disagreement case in the `planning_input.rs` tests (AC-N2).
- Fallout:
  - `PlannerScalars` literals and the planning-input fixtures (`planning_input.rs` and `preparation.rs` tests insert required keys).
  - Lightning's private-plan encoding, if it serializes the scalars (`src/private_plan.rs`; check before editing).
  - The lightning guest goes stale.
- Verify: `cargo test -p lightning-infill 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: AC-6 and AC-N2 pass and every existing lightning test is unchanged at N = 1.

## Step 9: Queue-packet holders (packets 12 and 13)

- Objective: the same two keys on `crosshatch-infill`, `lateral-lattice-infill`, `lateral-honeycomb-infill` (both keys), and on `monotonic-infill`, `locked-zag-infill` (alignment only).
- Surface:
  - Each manifest:
    - the `fill_multiline` table, sparse holders only;
    - the two no-default reader tables, all five.
  - `crosshatch-infill`: `density_adjusted = d/N` and `multiline_fill` before the clip, per `packet.spec.md` § Per-holder arithmetic. `repeat_ratio` and the 1.08 gate keep `d`.
  - `lateral-lattice-infill` / `lateral-honeycomb-infill`: pass N into `fill_surface_by_multilines` and every packet-13 formula that names `multiline`. Then call `remove_overlapped(lines, mm_to_units(s))` when `N > 1`.
  - All five: the per-region alignment term on the angle each module already resolves, applied before any `consistent_pattern` / reference-point rotation that uses the angle.
  - Tests: AC-7 and AC-12 in each crate's test file. Add AC-N1 and the `ModuleDefaultForHostKey` assertion to `crates/slicer-config/tests/model_alignment_keys_registry_tdd.rs`; all seven `fill_multiline` declarers now exist.
  - Packet 14's five angle-computing surface fillers are **not** in this step (`concentric-infill` is exempt): their alignment reads, their reader tables and their AC-12 cases ship inside packet 14's own module steps. Do not create those crates here.
- Fallout: each module's config struct and test literals; five guests go stale.
- Verify:
  - `cargo test -p crosshatch-infill 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, and the same for `lateral-lattice-infill`, `lateral-honeycomb-infill`, `monotonic-infill`, `locked-zag-infill`
  - `cargo test -p slicer-config --test model_alignment_keys_registry_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- Done when: AC-7, AC-12 and AC-N1 pass, and packets 12/13's own ACs are unchanged.

## Step 10: Parity, end to end, docs and closure

- Objective: prove both dispatch legs and the whole pipeline, then land the docs.
- Surface:
  - AC-15: one case per listed `integrated_parity_*` test in `crates/slicer-runtime/tests/contract/`. Each test is already registered in `contract/main.rs`; packet 12/13 register theirs.
  - New `crates/slicer-runtime/tests/e2e/model_rotation_alignment_e2e_tdd.rs`, registered in `crates/slicer-runtime/tests/e2e/main.rs`: AC-14. Write the 3MF in-test. Parse `;TYPE:` blocks from `SliceOutcome::gcode_text`.
  - Docs, per `packet.spec.md` § Docs impact:
    - `docs/02_ir_schemas.md` § IR 0 (the 1.2.0 → 1.3.0 bump and the field), the new `### Host-published per-object keys (Normative)` subsection in `docs/04_host_scheduler.md` after `### Config scope admission (Normative — ADR-0069)`, and the ADR-0025 amendment;
    - `DEV-193`: edit its row, keeping the ID;
    - `cargo xtask gen-config-docs`. Diff the generated deviations block and explain any row change.
  - Orchestrator follow-up, not an edit here: annotate ticket 221 with the `[FWD]`; note on packet 14 that it inherits AC-12's packet-14 paragraph (its AC-15 four cases: Composition, Gate-off, Negative-rotation, zero-rotation control) and Rule 8 case 4's **five-holder** extension (packet 14's five angle-computing surface fillers; `concentric-infill` is exempt); and cite the three tickets already filed by 212 — 255 (`docs/specs/orca-feature-gap/issues/255-port-internal-bridge-angle-from-lower-sparse-direction.md`), 256 (`docs/specs/orca-feature-gap/issues/256-unshipped-sparse-patterns-must-read-multiline-and-alignment.md`) and 257 (`docs/specs/orca-feature-gap/issues/257-gyroid-wave-spacing-uses-line-width-not-flow-spacing.md`). Do not re-file them.
- Verify:
  - `cargo xtask build-guests --check; echo "exit=$?"` → `0`
  - `cargo test -p slicer-runtime --test contract integrated_parity 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-runtime --test e2e model_rotation_alignment 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p slicer-runtime --test integration gcode_header_thumbnail_config_blocks 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - Every command in `packet.spec.md` § Verification, ending with the single `cargo xtask test --summary --workspace`, dispatched with a FACT pass/fail return.
  - The Rule 8 differential (`packet.spec.md` § Rule 8), with its table pasted into the closure record.
- Done when: every AC is green, the guests are fresh, the docs checks pass, and the Rule 8 table shows no unexplained port-vs-Orca difference. Every explained difference names its ticket (250, 254, 255, 256, 257, or a newly filed one).
