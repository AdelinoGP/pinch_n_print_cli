# Implementation Plan: runtime-planner-fidelity

All edits are test-only. Every test command runs under `set -o pipefail` and tees to `target/test-output.log`. Read results from the log and never re-run a test to see more output. Copy each roster to its own file before the next run overwrites the log. Paths are under `crates/slicer-runtime/` unless given in full. The disposition table in `packet.spec.md` is the authority for each change. Start only after row #24 has landed. When a spec stop condition fires, stop and record it under `## Deviations`.

## Step 0: Preconditions and before-rosters

- Objective: confirm #24 landed, then establish fresh guests and the baseline.
- Actions:
  - Confirm #24 is in the tree:
    - `rg -n '^\| runtime \| .*runtime-registration-and-merges' docs/specs/test-quality-remediation-plan.md` matches.
    - `rg -n 'name = "support_family_routing"' crates/slicer-runtime/Cargo.toml` has no match.
    - If either check fails, stop: #24 has not landed.
  - Run `cargo xtask build-guests --check` and judge by exit code (0 / 1 → `cargo xtask build-guests` and re-check / 3 → stop).
  - For each bucket `B` in `unit e2e integration executor`, run `cargo test -p slicer-runtime --test B -- --list 2>&1 | tee target/test-output.log`, then `cp target/test-output.log target/tqr25-B-before.list`.
  - Record `git rev-parse HEAD`, `git status --short`, and `grep -c '#\[test\]'` for every file in the spec's count table. If a before count differs from the table, the table is stale: re-derive the expected after count as before + the spec's delta, and record it.
- Verify: four non-empty `target/tqr25-*-before.list` files.
- Done when: the baseline is noted for `## Deviations`.

## Step 1: WORLD-Z on the real planner

- Surface:
  - `tests/unit/translated_object_z_floor_tdd.rs`: rewrite and rename the test per the spec. Build the cube `MeshIR` (a real identity-diagonal matrix, `m[0]=m[5]=m[10]=m[15]=1.0`, not `[0.0; 16]`, with `transform.matrix[14] = 10.0`, `world_z_extent: slicer_model_io::loader::object_world_z_extent(&obj)`, with a precondition assert that it equals `Some((10.0, 11.0))`). Call `slicer_runtime::run::prepare_prepass_context` with `layer_height`/`initial_layer_print_height` = `0.2`, `module_dirs = [<repo>/modules/core-modules]`, `no_default_module_paths = true` and `no_integrated_modules = false`. Read `ctx.plan.global_layers` Zs. Delete `ScriptedRunner`, `translated_layer_plan_fixture`, `surface_fixture`, `region_map_fixture`, `execution_plan_fixture`, `compiled_stage`, `compiled_module`, `loaded_module` and the now-unused imports.
  - `tests/unit/transformed_model_world_z_tdd.rs`: same entry for all three tests. The rotation case uses a 1×2×1 box with the existing `rot90_x` matrix (`world_z_extent == Some((-2.0, 0.0))` precondition). Delete `ScriptedLayerPlanningRunner`, `execution_plan_fixture`, `compiled_layer_planning_module`, `loaded_layer_planning_module` and the three `layer_plan_*` fixtures. Rename the translation test.
  - `tests/unit/multi_object_transform_world_z_tdd.rs`: same entry. Per-object `ObjectMesh.config.data["layer_height"]` is `ConfigValue::Float(0.4 / 0.2 / 0.3)`. Encode the native and catch-up expectations as literal arrays copied from the spec, and do not compute them from planner output. Rename both tests.
  - A small shared helper (e.g. a `fn planned_tops(mesh: Arc<MeshIR>) -> Vec<f32>` per file, or one in `tests/common/mod.rs` if it is used by more than one file) is allowed. Do not add it to any file #24 or #26 edits.
- Verify: `cargo test -p slicer-runtime --test unit -- translated_object_z_floor_tdd:: transformed_model_world_z_tdd:: multi_object_transform_world_z_tdd:: 2>&1 | tee target/test-output.log` shows `6 passed`. Then run the AC-N1 counterfactual: edit, run `--exact translated_object_z_floor_tdd::translated_object_plan_is_bed_relative`, record the failure, revert, and re-run green.
- Done when: AC-1, AC-2 and AC-N1 hold, and `cargo check -p slicer-runtime --all-targets` is clean.

## Step 2: Scenario 1 on the real planner and region mapper

- Surface: `tests/e2e/scenario_traces_tdd.rs`.
  - Replace the `scenario_1_*` body and the `region`/`layer` helpers it alone uses with a `prepare_prepass_context` run on two closed unit cubes (A 0.2, B 0.3).
  - Assert (1)–(5) from the spec, using literal expected arrays.
  - For (5), iterate `ctx.blackboard.region_map().expect(..).entries`. Group by `(object_id, region_id)` and compare the per-stage module-id lists of `RegionPlan.stage_modules` across layers.
  - Rename the test. Leave the other 10 tests untouched.
- Verify: `cargo test -p slicer-runtime --test e2e -- scenario_traces_tdd:: 2>&1 | tee target/test-output.log` shows `11 passed`.
- Done when: AC-3 holds.

## Step 3: support_invariants_wedge_tdd

- Surface: `tests/integration/support_invariants_wedge_tdd.rs`. Apply the sub-table exactly: 5 strengthened, 2 strengthened plus renamed, 4 deleted and 7 markers. `structural_points` and the helper fns stay as long as they are used. Remove `owned_*` helpers only if they become unused.
- Verify: `cargo test -p slicer-runtime --test integration -- support_invariants_wedge_tdd:: 2>&1 | tee target/test-output.log` shows `14 passed`.
- Done when: AC-4 and AC-8 hold. If `branch_points_match_entry_layer_z`'s exact equality fails, apply the stop condition.

## Step 4: live_layer_support_tdd decisions

- Surface: `tests/executor/live_layer_support_tdd.rs`.
  - In `mod planner_consuming_tier`, make `render_plan_directly`, `dispatch_support_opt` and `traditional_support_wasm` `pub(super)`. Leave `render_plan_directly`'s signature and its two existing callers unchanged. Do not add a `needs_support` parameter.
  - Rewrite the three Section A tests per the spec. Each one runs its painted, empty-plan or disabled case and its control in the same test.
  - Build the paint annotations as `HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>`, with one inner `Vec` per polygon and one `Some(PaintValue::Flag(true))` per contour edge.
- Verify: `cargo test -p slicer-runtime --test executor -- live_layer_support_tdd:: 2>&1 | tee target/test-output.log` shows `13 passed`.
- Also rename the enforcer test and implement case (c) as the `paint_policy_for` classification (`Enforced` versus the `DefaultEligible` control) plus a painted render with at least 1 path.
- Done when: AC-5 holds.

## Step 5: support_disabled_no_output with evidence

- Surface:
  - `tests/integration/support_disabled_no_output.rs`: rewrite `pub fn support_disabled_no_output()` per the spec, and delete `NoSupportLayerRunner` and the now-unused imports.
  - `tests/integration/traditional_support_family.rs` and `tests/integration/tree_support_family.rs`: delete only the trailing `crate::support_disabled_no_output::support_disabled_no_output();` line in each.
  - `tests/integration/main.rs` is unchanged.
- Verify: `cargo test -p slicer-runtime --test integration -- --exact support_disabled_no_output 2>&1 | tee target/test-output.log` shows `1 passed`. `cargo test -p slicer-runtime --test integration -- traditional_support_family:: tree_support_family:: 2>&1 | tee target/test-output.log` shows `2 passed`.
- Done when: AC-6 holds.

## Step 6: support geometry bracket identity

- Surface: `tests/executor/support_geometry_slice_consumption_tdd.rs`. Rename and rewrite the bracket test's assertion. Keep its fixture (two layers, `small` at 0.2 and `big` at 0.4).
- Verify: `cargo test -p slicer-runtime --test executor -- support_geometry_slice_consumption_tdd:: 2>&1 | tee target/test-output.log` shows `8 passed`.
- Done when: AC-7 holds.

## Step 7: After-rosters, census, ledger, gates

- Actions:
  - Repeat Step 0's `-- --list` capture into `target/tqr25-*-after.list` and diff each pair. Expected: `integration` loses the 4 retired names and swaps the 2 renamed ones. `unit`, `e2e` and `executor` show only the renames from the spec. No other differences.
  - Regenerate the `slicer-runtime` census array from `cargo metadata --no-deps --format-version 1` (format and ordering exactly as #24 wrote it). Expect no diff. Record the before and after target counts (22 / 22) and the per-file `#[test]` counts.
  - Edit only the `| runtime |` row of §7 in `docs/specs/test-quality-remediation-plan.md`, in place, keeping #24's content. The row records:
    - state: `#24 runtime-registration-and-merges done; #25 runtime-planner-fidelity done; #26 open`
    - changed and renamed symbols, and the 4 retirements with survivors
    - validation: the four bucket commands
    - gaps: the four `[FWD]` items
  - Append the baseline, the AC-N1 failure line and the counts to `## Deviations`.
- Verify: every command in the spec's Verification section. `rg -n '^\| runtime \| .*runtime-planner-fidelity' docs/specs/test-quality-remediation-plan.md` gives one match, and `rg -c '^\| runtime \|' docs/specs/test-quality-remediation-plan.md` prints `1`.
- Done when: AC-9, AC-10 and AC-11 hold and all gates are green.
