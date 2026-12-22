# Implementation Plan: part-cooling fan family and FanMover

## Before Step 1

Do not start until packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` has `status: implemented`. This packet consumes packet 56's post-slowdown layer time, and both packets bump the finalization WIT package. Re-derive these four values at the step that uses them; never copy them from this plan:

- the `.wit` package version;
- `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION`;
- the next free ADR number;
- the `HOST_RUNTIME_KEYS` census.

Every step leaves the tree compiling. Run `cargo xtask build-guests --check` and judge it by exit code before interpreting any guest or dispatch failure. Steps 1–3 change no G-code output. Steps 4–6 change default output; the packet's Design notes list those changes as intended. When a default-behaviour test goes stale, re-record it to the canonical value and never weaken the canonical port.

Write each new test red first (TDD), and record its expected values, hand-derived, in the test comment together with the oracle function name.

## Step 1: Point-annotation IR carrier, SDK builder and emitter

- Objective: add the entity-keyed mid-path annotation carrier end to end on the native path, and record it in an ADR.
- Surface:
  - `crates/slicer-ir/src/slice_ir.rs`:
    - add the new `EntityPointAnnotation` struct, documented like `EntitySpeedProfile`;
    - add `LayerCollectionIR.point_annotations: Vec<EntityPointAnnotation>` with `#[serde(default)]`;
    - add the field to `impl Default for LayerCollectionIR`;
    - bump `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` by an additive minor, and append a history line to its doc comment;
    - re-export the struct from `crates/slicer-ir/src/lib.rs`.
  - `crates/slicer-sdk/src/traits.rs`:
    - add `FinalizationOutputBuilder::push_point_annotation(&mut self, layer_index: u32, entity_id: u64, point_index: u32, kind: LayerAnnotationKind) -> Result<(), String>`. It validates the layer the way `push_annotation` does, and the entity id against that layer's entities;
    - make `apply_to` append to `point_annotations` in push order.
  - `crates/slicer-gcode/src/emit.rs`:
    - in `DefaultGCodeEmitter::emit_instance`, build a per-entity map of point annotations and apply the roll-forward rule from the packet's Design notes inside the loop over `kept_indices_buf`, plus the past-the-end flush after the last `Move`;
    - in `partition_instance_rows`, filter `point_annotations` by row entity id, exactly as `speed_profiles` is filtered.
  - Production `LayerCollectionIR {` literals gain `point_annotations`. Re-derive the list with `rg 'LayerCollectionIR \{' --type rust --glob '!**/tests/**'`. The authoring-time list is:
    - `slicer_runtime::anchored_rows::solo_row`;
    - `slicer_runtime::layer_executor::execute_single_layer_inner`;
    - `slicer_runtime::layer_executor::prestage_layer_collection_if_path_optimization`;
    - `slicer_sdk::traits` `apply_to`;
    - `slicer_wasm_host::dispatch::apply_finalization_pushes`, which takes `Vec::new()` here and is wired in Step 2;
    - `slicer_gcode::emit::partition_instance_rows`.
  - New ADR file `entity-point-annotations-side-table.md` in `docs/adr/`, prefixed with the next free four-digit number. Derive it with `ls docs/adr | sort | tail -1` at the moment you create the file. The ADR records:
    - the decision: an `entity_id`-keyed additive side table, and why it extends ADR-0052's pattern;
    - the roll-forward emission rule;
    - the anchor contract: `point_index` refers to the entity's final `path.points`. An index past the end is legal and flushes after the last move. A finalization module that rewrites an entity's points (`SetPathPoints`) after annotations were pushed for it owns re-anchoring them. Today `part-cooling` runs after `overhang-classifier-default` (`ir_write_read` edge), so no current module does this;
    - the three rejected alternatives from the packet's Design notes.
- New contract: `pub struct EntityPointAnnotation { pub entity_id: u64, pub point_index: u32, pub kind: LayerAnnotationKind }`. Derive `Debug, Clone, PartialEq, Serialize, Deserialize`.
- Fallout:
  - Test literals: `cargo xtask check-literals` flags exhaustive-waiver literals. Add the field where a waiver keeps the literal exhaustive.
  - Grep for tests that assert the old schema-version value: `rg 'minor: 4' crates --type rust` near `LAYER_COLLECTION`. Update them in this step.
- Tests:
  - New `crates/slicer-gcode/tests/point_annotation_emission_tdd.rs` (AC-1). It is auto-discovered as a standalone binary.
  - New case `point_annotations_follow_entity_rows` in `crates/slicer-gcode/tests/by_object_emission_tdd.rs` (AC-2).
  - New `point_annotation` cases in `crates/slicer-sdk/tests/finalization_builder_tdd.rs` (AC-3, native half).
- Verify:
  - `cargo check --workspace --all-targets`
  - `cargo xtask check-literals`
  - `cargo test -p slicer-gcode --test point_annotation_emission_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-sdk --features test --test finalization_builder_tdd -- point_annotation` (the target has `required-features = ["test"]`)
- Done when: AC-1 and AC-2 are green, and the native half of AC-3 is green. A layer with no `point_annotations` emits byte-identical G-code; the existing `crates/slicer-gcode` suites stay green.

## Step 2: WIT builder method and host marshalling

- Objective: expose `push-point-annotation` to guests through an additive minor bump of `slicer:finalization-layer-finalization`.
- Surface:
  - `crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit`: add `push-point-annotation: func(layer-index: layer-idx, entity-id: u64, point-index: u32, kind: annotation-kind) -> result<_, string>;` to `finalization-output-builder`, then bump the package minor.
  - `crates/slicer-schema/src/lib.rs`: update the `wit_package` string for `run_finalization` and any assertion that pins it.
  - `crates/slicer-wasm-host/src/dispatch.rs`: the host implementation of the builder resource records the push, and `apply_finalization_pushes` writes it to `LayerCollectionIR.point_annotations`. Use the same layer and entity validation as Step 1.
  - `crates/slicer-macros/src/lib.rs` finalization glue, if the guest-side builder adapter enumerates methods: forward to `FinalizationOutputBuilder::push_point_annotation`.
- New contract: the WIT signature above.
- Fallout:
  - the two `#run` pins in `modules/core-modules/part-cooling/tests/slicer_module_binding_tdd.rs`;
  - `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` assertions on this package;
  - `docs/03_wit_and_manifest.md` and `crates/slicer-schema/wit/README.md` version lines (Docs impact).
  - Rebuild every guest: `cargo xtask build-guests --force`.
- Tests: new `finalization_point_annotation` case under `crates/slicer-wasm-host/tests/contract/` (register it in that binary's `main.rs`). With no guest involved, it calls the host implementation of the `finalization-output-builder` resource's `push-point-annotation`, then `apply_finalization_pushes`, and asserts the same `LayerCollectionIR.point_annotations` as the native path (AC-3). Real-guest coverage is AC-17 (Steps 5 and 6).
- Verify:
  - `cargo xtask build-guests --force; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p slicer-schema`
  - `cargo test -p part-cooling --test slicer_module_binding_tdd`
  - `cargo test -p slicer-wasm-host --test contract -- finalization_point_annotation 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract -- wit_drift`
- Done when: AC-3 and AC-4 are green and `build-guests --check` exits 0.

## Step 3: Producer stamping predicate

- Objective: make `classic-perimeters` and `arachne-perimeters` stamp `overhang_distance_mm` whenever the overhang fan consumes it.
- Surface:
  - `crates/slicer-sdk/src/config_predicates.rs`:
    - new `overhang_fan_consumes_distances(config) -> Result<bool, ConfigReadError>`, true when `enable_overhang_bridge_fan` is on and `overhang_fan_threshold != "0%"`;
    - new `overhang_distances_consumed_or_inactive(config) -> bool`, true when `overhang_annotations_consumed_or_inactive` is true or `overhang_fan_consumes_distances` is `Ok(true)`.
  - `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs`: the stamping decision (the call sites of `overhang_annotations_consumed_or_inactive`) switches to the new predicate.
  - `modules/core-modules/overhang-classifier-default` is left unchanged.
  - `classic-perimeters.toml` and `arachne-perimeters.toml` declare these two keys. Step 4 declares the same two keys in part-cooling, so declare them here with the definitions Step 4 will use:
    - `enable_overhang_bridge_fan`: `bool`, `true`, group `Cooling`;
    - `overhang_fan_threshold`: `enum`, values `["0%","10%","25%","50%","75%","95%"]`, default `"95%"`, group `Cooling`.
- Tests:
  - unit tests in `config_predicates.rs`'s `mod tests` (AC-12, predicate half);
  - new `modules/core-modules/classic-perimeters/tests/overhang_distance_stamping_tdd.rs`, a two-layer overhang fixture with speed bands at 0 and the fan on (AC-12).
- Verify:
  - `cargo test -p slicer-sdk --lib config_predicates`
  - `cargo test -p classic-perimeters --test overhang_distance_stamping_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p arachne-perimeters`
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
- Done when: AC-12 is green and the existing `overhang-classifier-default` tests are unchanged and green.

## Step 4: part-cooling keys and layer-level decisions

- Objective: port the `change_extruder_set_fan` prologue and the auxiliary fan.
- Surface:
  - `modules/core-modules/part-cooling/part-cooling.toml`:
    - declare `initial_layer_fan_speed`, `internal_bridge_fan_speed`, `support_material_interface_fan_speed`, `ironing_fan_speed`, `overhang_fan_threshold`, `additional_cooling_fan_speed` and `auxiliary_fan`, using the table in the packet's Design notes;
    - add `LayerCollectionIR.point_annotations` to `writes`.
  - `modules/core-modules/part-cooling/src/lib.rs`:
    - `PartCooling::from_config` makes the new required reads. The enum key is validated against the six values; anything else is an `Err` (AC-N1).
    - Replace `base_fan_percent` / `overhang_percent` with one `layer_fan_state(layer_index, layer_time) -> LayerFanState`. It is a private struct carrying `{ base, overhang, overhang_control, internal_bridge, internal_bridge_control, supp_interface, supp_interface_control, ironing, ironing_control, additional }`, all in percent. It ports the override, the anchored ramp, the factor ramp, the gates and the close-window zeros in canonical order.
    - `run_finalization`:
      - push `push_fan_speed` as today;
      - then push the auxiliary `Raw("M106 P2 S…")` on change when `auxiliary_fan` is on, tracking the previous value from `-1`;
      - after the trailing `M107`, push `M106 P2 S0` when `auxiliary_fan` is on;
      - restructure the `fan_max_speed == 0.0` short-circuit so the auxiliary channel still runs.
- Fallout:
  - `modules/core-modules/part-cooling/tests/cooling_config_schema_tdd.rs` gains the new keys (AC-13).
  - Default-path tests in `tests/part_cooling_tdd.rs` and `src/property_tests.rs` keep passing; this step changes no default output, because the auxiliary fan defaults off and `initial_layer_fan_speed` defaults to `-1`.
- Tests: new `modules/core-modules/part-cooling/tests/fan_family_parity_tdd.rs` with `initial_layer_override_and_anchored_ramp` (AC-5), `auxiliary_fan_channel` (AC-11) and `rejects_wrong_key_types` (AC-N1).
- Verify:
  - `cargo test -p part-cooling --test fan_family_parity_tdd --test cooling_config_schema_tdd --test part_cooling_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p part-cooling --features property_testing`
- Done when: AC-5, AC-11, AC-13 (part-cooling half) and AC-N1 (part-cooling half) are green.

## Step 5: part-cooling per-segment requests

- Objective: replace the whole-entity `BridgeInfill` bump with the canonical per-segment request machine, written through `push_point_annotation`.
- Surface: `modules/core-modules/part-cooling/src/lib.rs`.
  - New private `segment_requests(entity, prev_point_flags, state) -> Vec<(u32, f32)>`. For each extruding segment `i >= 1` it yields the target percent, using the OVERHANG arms, the INTERNAL_BRIDGE / SUPP_INTERFACE / IRONING role requests and the priority order from the packet's Design notes. Overlap is `min(curr, next)` with `next = i+1`, or `i` at the end.
  - `run_finalization` walks `view.ordered_entities()` in order. It carries `current_percent` (which starts at the layer base) and the per-request on/off flags across entities, and pushes `Raw("M106 S{percent_to_fan_s(p)}")` at `(entity_id, i)` only when `p != current_percent`. Requests fire only on layers outside the close window, per `LayerFanState`; on layer 0 with the override, every `*_control` is false.
  - Delete `is_overhang_role` and the `after_entity_index` bump/restore block.
  - `cooling_decision_for_event` returns `percent_to_fan_s` of the first non-base target that `segment_requests` finds in the view, or of the base. Update the independent oracle in `src/property_tests.rs` to match. Keep its non-vacuity requirement.
- Fallout:
  - `crates/slicer-runtime/tests/integration/gcode_part_cooling_emission_tdd.rs` and `crates/slicer-runtime/tests/contract/integrated_parity_part_cooling_tdd.rs` assert the old between-entity bump. Re-derive their expected annotations from the canonical rule; do not delete the assertions.
  - `compare_finalization_layer` (`crates/slicer-runtime/tests/common/parity_invariants.rs`) gains a `point_annotations` comparison. Any native/wasm mismatch it surfaces for other callers is investigated, not waived.
- Tests in `fan_family_parity_tdd.rs`:
  - `internal_bridge_speed_fallback_and_ungated_override` (AC-6)
  - `support_interface_and_ironing_requests` (AC-7)
  - `request_priority_overhang_over_internal_bridge` (AC-8)
  - `overhang_wall_threshold_pre_and_cur` (AC-9)
  - `constant_arm_when_no_distances` (AC-10)
  - `no_commands_when_requests_inactive` (AC-N2)
- Verify:
  - `cargo test -p part-cooling 2>&1 | tee target/test-output.log`
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p slicer-runtime --test contract -- integrated_parity_part_cooling`
  - `cargo test -p slicer-runtime --test integration -- gcode_part_cooling_emission`
- Done when: AC-6 through AC-10, AC-N2 and the part-cooling half of AC-17 are green.

## Step 6: fan-mover core module

- Objective: port canonical `FanMover` as a `PostPass::TextPostProcess` core module.
- Surface:
  - New crate `modules/core-modules/fan-mover/`:
    - `Cargo.toml` (mirror `part-cooling`'s dependencies; no `slicer-core`);
    - `fan-mover.toml`: id `com.core.fan-mover`, `[stage] id = "PostPass::TextPostProcess"`, `reads = ["GCodeIR"]`, `writes = ["GCodeIR"]`, and the four keys. `part_cooling_fan_min_pwm` must be identical to part-cooling's declaration;
    - `src/lib.rs`, implementing `PostpassModule::run_text_postprocess` (`crates/slicer-sdk/src/traits.rs`) through `#[slicer_module]`;
    - `wit-guest/Cargo.toml` and the guest source, copied from `part-cooling`'s layout;
    - `tests/fan_mover_tdd.rs` and `tests/fan_mover_config_schema_tdd.rs`.
  - `src/lib.rs` carries the OrcaSlicer porting header (`docs/ORCASLICER_ATTRIBUTION.md`, source `src/libslic3r/GCode/FanMover.cpp`). It ports these functions exactly:
    - `FanMover::process_gcode`;
    - `_process_gcode_line`, covering G0/G1 timing at `F/60`, `M82`/`M83`, `;TYPE:` role tracking and the `; custom gcode` barriers;
    - `_remove_slow_fan`;
    - `_put_in_middle_G1` / `_print_in_middle_G1`, including the 10–90% split rule and canonical number formatting;
    - `_set_fan`;
    - `get_fan_speed`, for `M106` with no `P` or with `P1`, and `M107`;
    - the kickstart arms.
  - Chunking and the disabled gate follow the packet's Design notes.
  - Workspace registration:
    - root `Cargo.toml` members;
    - `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}`: the `fan-mover` feature, the manifest-path table, and a five-field `integrated_registry!` row `(feature, manifest, module, id, origin)` with no `StageFamily`; its manifest `[stage] id = "PostPass::TextPostProcess"` resolves through `slicer_schema::stage_by_id`/`STAGES` to `TIER_POSTPASS`;
    - `crates/pnp-cli/Cargo.toml`: `integrated-fan-mover`, so that `xtask/src/dist.rs` validates.
- Fallout: core-module census tests. Grep `rg -l 'com.core.machine-gcode-emit' crates/*/tests` and update any per-module inventory to include `com.core.fan-mover`, keeping the inventory exhaustive. `crates/slicer-scheduler/tests/contract/core_module_ir_access_contract_tdd.rs` must accept the new module's `[ir-access]`.
- Tests:
  - `disabled_returns_input_verbatim` (AC-14)
  - `speedup_moves_and_splits_g1` (AC-15)
  - `overhangs_only_and_kickstart` (AC-16)
  - `rejects_wrong_key_types` (AC-N1)
  - the schema test (AC-13, fan-mover half)
  - new `crates/slicer-runtime/tests/contract/integrated_parity_fan_mover_tdd.rs`, registered in `crates/slicer-runtime/tests/contract/main.rs`, modelled on `integrated_parity_part_cooling_tdd.rs` (AC-17)
- Verify:
  - `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"`
  - `cargo test -p fan-mover 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract -- integrated_parity_fan_mover`
  - `cargo test -p slicer-integrated-modules`
  - `cargo xtask dist --edition integrated --debug`
- Done when: AC-13 through AC-17 and AC-N1 are green, and a default `pnp_cli slice` produces G-code byte-identical to the pre-module output on one reference model. Compare with `cmp`, and record the model and both commands in the closure record.

## Step 7: Docs, gates, cost measurement and the Rule 8 differential

- Objective: land the docs, prove the gates, and produce the closure evidence.
- Surface: the docs listed in the packet's Docs impact, and `cargo xtask gen-config-docs`.
- Cost measurement: on one reference model, time a default `pnp_cli slice --release` with and without `fan-mover` in the module dir, five runs each. Record the medians, the model, `git rev-parse HEAD` and the uncommitted state in the closure record. The impact is currently unmeasured, so record no claim beyond what this measures.
- Rule 8 differential:
  - Setup: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` against `pnp_cli slice --module-dir modules/core-modules`, with presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`) and keys overridden on the CLI. Synthetic models: the ∩-arch with a bridge (ticket 161's), a 45°/70° overhang wedge, a supported part with interface layers, and an ironed top plate.
  - Cases, each at a non-default value:
    1. AC-5's override and anchored ramp, plus the plain `close = 0` ramp. This is the open [FWD] question.
    2. `internal_bridge_fan_speed` at `-1`, `10` and `90`.
    3. `support_material_interface_fan_speed = 0`.
    4. `ironing_fan_speed = 60`.
    5. `overhang_fan_threshold` at `0%`, `25%`, `50%` and `95%`. Compare the count and the layer of the `M106` toggles on the wedge.
    6. `auxiliary_fan = 1` with `additional_cooling_fan_speed = 70` and `close = 1`.
    7. `fan_speedup_time` at `0.5` and `-0.5` with `fan_speedup_overhangs = 0`.
    8. `fan_kickstart = 0.5`.
  - Record: paste a per-case port-vs-Orca table into the closure record. Equality is judged per layer on fan values. Placement is judged by the role/segment at which the `M106` appears.
  - Divergences: any divergence not listed in the packet's Design notes is a bug to fix, or a new ticket under Rule 9 with a re-derived fact.
- Verify:
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality --report`
  - `cargo xtask build-guests --check; echo "exit=$?"` (expect 0)
  - every grep check in the packet's Docs impact
- Done when:
  - every Verification command in `packet.spec.md` passes;
  - the differential table and the cost measurement are in the closure record;
  - the statuses of tickets 173, 189, 243, 244 and 245 are cited.
