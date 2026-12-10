---
packet: test-quality-remediation_17_gcode
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (§5.4; queue row #17; gcode/DUP-GCODE, gcode/EMISSION, gcode/§2 twin)
---

# slicer-gcode test-quality wave

## Goal

The slicer-gcode duplicate test pairs named by §5.4 are merged into single survivors that keep the union of their cases. The two feedrate negative tests drive real `DefaultGCodeEmitter` output through the same predicates the positive tests use, and a corruption control proves those predicates reject. The `emit.rs` twin of the crate-root role-marker test is gone.

## Why

§5.4 records three problems:

- **DUP-GCODE.** Several tests repeat a neighbour's input and assertion, or assert a strict subset of it. In `gcode_relative_extrusion_tdd.rs` each `rejects_*` test mirrors a positive test. Its "negative" framing adds no rejection case, and the monotonic-E pair is weak: `e_values_are_per_move_deltas` checks only `0 < delta < 5`, and its absolute inputs (`0.05..=0.50`) already satisfy that, so absolute emission would pass. Four more files contain a test that a neighbour subsumes.
- **EMISSION.** `rejects_only_retract_speed` and `rejects_stale_f_window` (`gcode_feedrate_emission_tdd.rs`) build a hand-made `Vec<GCodeCommand>` with `f: None` and then run a local copy of the predicate on it. They never call the emitter, so they check the test's own scaffolding (`docs/22_test_quality.md`, scaffolding self-assertion and self-referential oracle).
- **§2 twin.** `base_interface_role_maps_to_support_interface_marker` exists twice: once at the crate root in `crates/slicer-gcode/src/lib.rs` (the `--exact` owner) and once in `emit::tests` in `crates/slicer-gcode/src/emit.rs`, with an identical body.

All edits are test-only and confined to one crate, so plan §4 gives them one queue row. The row was held for the OpenSCAD line (PR #12, merge `fd9d5463`, an ancestor of HEAD). Every item below was re-grounded against the post-merge tree on 2026-11-28.

## Scope

- In: test code in these files:
  - `crates/slicer-gcode/tests/gcode_relative_extrusion_tdd.rs`
  - `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs`
  - `crates/slicer-gcode/tests/finalization_aware_travel_tdd.rs`
  - `crates/slicer-gcode/tests/m73.rs`
  - `crates/slicer-gcode/tests/thumbnail_formats_tdd.rs`
  - `crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs`
  - the `#[cfg(test)] mod tests` in `crates/slicer-gcode/src/emit.rs`
- In: the `slicer-gcode` key of `docs/specs/test-quality-remediation-census.json`, and the `gcode` row of plan §7.
- Out: `crates/slicer-gcode/tests/property_gcode.rs` (`required-features = ["property_testing"]`). The proptest program owns it. Do not edit or retire it. It is recorded in the census only.
- Out: `absolute_mode_gcode_retract_emits_updated_absolute_e_position` in `gcode_relative_extrusion_tdd.rs`, the regression test that the OpenSCAD merge added. It survives unchanged.
- Out: the crate-root `base_interface_role_maps_to_support_interface_marker` in `crates/slicer-gcode/src/lib.rs` and its `--exact` comment. Both are retained untouched.
- Out: all production code, including `DefaultGCodeEmitter`, `DefaultGCodeSerializer`, `GcodeFlavor`, `filament_stats_comment_block`, `serialize_thumbnail_block` and `reconcile_finalization_travel`.
- Out: `gcode_emit_tdd.rs`, which the merge also changed. No §5.4 item names it, and it is only cited as a survivor.

## Depends on

None. Rows #15, #16 and #18–#27 export no symbols that this packet consumes.

## Design notes

### Item dispositions (grounded 2026-11-28, HEAD `e213f3c7`)

| Plan item | Disposition | Evidence / action |
|---|---|---|
| DUP-GCODE `rejects_m82_in_relative_mode` vs `default_is_relative_m83` | FIX: retire the subset | Both use the same input (`make_gcode_ir(&[0.1, 0.2, 0.35])`), the same `DefaultGCodeSerializer::new()`, and the same no-`M82` assertion. The positive test also pins exactly one `M83`. |
| DUP-GCODE `rejects_m83_or_deltas_in_absolute_mode` vs `absolute_mode_when_flag_false` | FIX: merge as a union | The negative test uses a second input, `[0.1, 0.2, 0.35]` with `absolute = true`, and asserts only no-`M83`. Despite its name, it checks no deltas. The survivor `absolute_mode_when_flag_false` iterates over both inputs, `[0.12345, 0.24690, 0.37035]` and `[0.1, 0.2, 0.35]`. For each it pins exactly one `M82`, no `M83`, and every emitted E within `1e-4` of the IR value. |
| DUP-GCODE `rejects_monotonic_e_run` vs `e_values_are_per_move_deltas` | FIX: merge and strengthen | The survivor `e_values_are_per_move_deltas` iterates over both inputs, `[0.05, 0.12, 0.22, 0.35, 0.50]` and `(1..=8).map(\|i\| i as f32 * 0.15)`. For each it asserts that the parsed relative-mode E tokens equal the successive differences of the absolute inputs within `1e-5` (the serializer prints `{:.5}`), with the same count. Absolute emission would then fail on both inputs. The old `< 5.0` / `> 0.0` bounds are implied, so no pin is loosened. |
| DUP-GCODE `rejects_xyzf_drift_across_modes` vs `xyzf_unchanged_across_modes` | FIX: retire the subset | Same input and same per-line token equality. The positive test also asserts equal line counts, which the negative test omits. |
| DUP-GCODE `default_is_marlin` (`gcode_flavor_dialect_tdd.rs`) | FIX: retire | Its single `assert_eq!(GcodeFlavor::default(), GcodeFlavor::Marlin)` is the final line of `flavor_parses_five_config_strings`. `unknown_flavor_falls_back_to_marlin` also pins the `Self::default()` fallback. |
| DUP-GCODE wipe-tower order (`finalization_aware_travel_tdd.rs`) | FIX: merge as a union | `reconciliation_preserves_model_extrusion_entity_order_with_wipe_tower` (`[OuterWall, WipeTower, OuterWall]`) asserts the same four invariants (length, roles, `topo_order`, first points) as `reconciliation_preserves_model_extrusion_entity_order` (`[Skirt, OuterWall, WipeTower, OuterWall, InnerWall]`). Its comment says "adding travel_moves", but it asserts none. The survivor `reconciliation_preserves_model_extrusion_entity_order` runs the four invariants over both fixtures. Travel-move routing through the tower stays owned by `wipe_tower_geometry_is_included_in_travel_reconciliation`. |
| DUP-GCODE density fallback (`m73.rs`) | FIX: retire the subset | `filament_stats_block_falls_back_to_first_density_for_missing_tools` calls `filament_stats_comment_block(&two_tool_estimate(), &[1.24])` and checks that the `"; filament used [g] = 2.98, 1.49"` line is present. `filament_stats_block_two_tools_with_density` calls it with the same arguments and pins the whole four-line block, including that line. Move the fallback rationale ("a shorter list falls back to the first entry") into the survivor's doc comment. |
| DUP-GCODE tag/framing (`thumbnail_formats_tdd.rs`) | FIX: retire | `rendered_thumbnail_format_tag_png` checks only that `"; thumbnail begin 48x48 "` appears for a PNG entry. `serialize_thumbnail_block_single_png_entry_framing` pins the full `"; thumbnail begin 48x48 {len}\n"` line for the same format and size, plus the sentinels and wrapping. Tag strings stay pinned by `thumbnail_format_tag_strings`, and the non-PNG tag stays pinned in framing by `serialize_thumbnail_block_multi_entry_ordering` (`thumbnail_JPG`). |
| EMISSION `rejects_only_retract_speed`, `rejects_stale_f_window` | FIX: real emitter + corruption control | See "Feedrate predicates" below. |
| §2 twin `emit::tests::base_interface_role_maps_to_support_interface_marker` | FIX: delete | Its body is identical to the crate-root `base_interface_role_maps_to_support_interface_marker` in `crates/slicer-gcode/src/lib.rs`, which stays, together with its AC-8 `--exact` comment. |
| §2 review `emit::tests::default_gcode_emitter_stores_slicer_version` | FIX: retire | It constructs `DefaultGCodeEmitter::new("1.0.0-test")` and reads the field back through `slicer_version()`, a getter with no non-test caller (`rg 'slicer_version\(\)' --type rust`). The stored version's real consumer is the `GCodeIR` metadata built in `DefaultGCodeEmitter::emit_from_reconciled_layers` (`crates/slicer-gcode/src/emit.rs`). `emit_empty_layers_produces_minimal_gcode_ir` (`crates/slicer-gcode/tests/gcode_emit_tdd.rs`) pins that through the emitter: `assert_eq!(gcode_ir.metadata.slicer_version, "1.0.0-test")`. |

No §5.4 premise was falsified by the merge. The merge added `absolute_mode_gcode_retract_emits_updated_absolute_e_position` and `property_gcode`. Both are out of scope.

### Feedrate predicates

Add two file-local helpers to `gcode_feedrate_emission_tdd.rs`. Both are pure functions of a `&GCodeIR`:

- `passes_distinct_feedrate_contract(ir: &GCodeIR) -> bool`: at least 2 distinct `Move.f` bit patterns, and at least one `f > 600.0`. This is the existing predicate.
- `max_moves_without_f(ir: &GCodeIR) -> usize`: the longest run of consecutive `Move`s with `f == None`.

Then:

- `distinct_feedrates_present` asserts `passes_distinct_feedrate_contract(&gcode_ir)` on its existing emitter output.
- `f_token_within_200_lines` keeps its per-`Move` `f.is_some()` check unchanged. No `max_moves_without_f` assertion is added there, because the per-`Move` check already implies it (it would be decorative); the predicate is exercised by `rejects_stale_f_window`.
- `rejects_only_retract_speed` builds the `distinct_feedrates_present` layer and emits it through `DefaultGCodeEmitter::new`. It asserts the predicate passes on the real output, then applies the corruption: a clone with every `GCodeCommand::Move { f, .. }` set to `None`, every other command (retracts included) untouched. It asserts:
  - the corrupted IR has the same nonzero `Move` count as the original;
  - `passes_distinct_feedrate_contract` returns `false` on the corrupted IR.
- `rejects_stale_f_window` emits one `OuterWall` entity of 260 non-collinear points (a zigzag such as `p189_point(i as f32, (i % 2) as f32)`) through `DefaultGCodeEmitter::new_with_config(..).with_resolved_config(p189_no_simplification_config())`. It asserts:
  - the real output has more than 200 `Move`s and `max_moves_without_f == 0`;
  - after the same `f`-clearing corruption, `max_moves_without_f` is greater than 200.

Rejected alternative: deleting both negatives as unfalsifiable. The plan asks for a corruption control, and without one the positive predicates would have no witness that they can fail.

### Survivor map

| Retired / merged | File | Surviving coverage |
|---|---|---|
| `rejects_m82_in_relative_mode` | `gcode_relative_extrusion_tdd.rs` | `default_is_relative_m83` |
| `rejects_m83_or_deltas_in_absolute_mode` | `gcode_relative_extrusion_tdd.rs` | `absolute_mode_when_flag_false` (now covers both inputs) |
| `rejects_monotonic_e_run` | `gcode_relative_extrusion_tdd.rs` | `e_values_are_per_move_deltas` (both inputs, exact deltas) |
| `rejects_xyzf_drift_across_modes` | `gcode_relative_extrusion_tdd.rs` | `xyzf_unchanged_across_modes` |
| `default_is_marlin` | `gcode_flavor_dialect_tdd.rs` | `flavor_parses_five_config_strings`; `unknown_flavor_falls_back_to_marlin` |
| `reconciliation_preserves_model_extrusion_entity_order_with_wipe_tower` | `finalization_aware_travel_tdd.rs` | `reconciliation_preserves_model_extrusion_entity_order` (both fixtures); `wipe_tower_geometry_is_included_in_travel_reconciliation` |
| `filament_stats_block_falls_back_to_first_density_for_missing_tools` | `tests/m73.rs` | `filament_stats_block_two_tools_with_density` |
| `rendered_thumbnail_format_tag_png` | `thumbnail_formats_tdd.rs` | `serialize_thumbnail_block_single_png_entry_framing`; `thumbnail_format_tag_strings`; `serialize_thumbnail_block_multi_entry_ordering` |
| `emit::tests::base_interface_role_maps_to_support_interface_marker` | `src/emit.rs` | crate-root `base_interface_role_maps_to_support_interface_marker` (`src/lib.rs`) |
| `emit::tests::default_gcode_emitter_stores_slicer_version` | `src/emit.rs` | `emit_empty_layers_produces_minimal_gcode_ir` (`gcode_emit_tdd`) |

### Census (before → after)

Counts were derived on 2026-11-28. The implementer re-derives them before editing.

- **Targets.** No target is added or removed. The committed `slicer-gcode` key lists 14 entries, while `cargo metadata --no-deps --format-version 1` lists 18 test targets. The key is missing `gcode_emit_owned_parity_tdd` (`[]`), `pressure_advance_emission_tdd` (`[]`), `volumetric_auto_speed_tdd` (`[]`) and `property_gcode` (`["property_testing"]`). After this packet the key lists all 18.
- **`#[test]` counts per edited file** (`grep -c '#\[test\]'`) and harness rosters (`-- --list`):

  | File | Before | After | Roster before → after |
  |---|---|---|---|
  | `crates/slicer-gcode/tests/gcode_relative_extrusion_tdd.rs` | 10 | 6 | 10 → 6 |
  | `crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs` | 11 | 10 | 11 → 10 |
  | `crates/slicer-gcode/tests/finalization_aware_travel_tdd.rs` | 5 | 4 | 5 → 4 |
  | `crates/slicer-gcode/tests/m73.rs` | 6 | 5 | 6 → 5 |
  | `crates/slicer-gcode/tests/thumbnail_formats_tdd.rs` | 29 | 28 | 29 → 28 |
  | `crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs` | 17 | 17 | 17 → 17 |
  | `crates/slicer-gcode/src/emit.rs` | 9 | 7 | `--lib` 31 → 29 |

### Constraints

- Test-only. A production defect found while implementing becomes an Open-questions follow-up, not a fix.
- No pin is loosened. The `1e-4` absolute-E tolerance, the exact `M82`/`M83` counts, the four-line m73 block, the PNG begin-line pin and every feedrate value pin stay exact.
- New struct literals of watched types (`LayerCollectionIR`, `PrintEntity`, `ExtrusionPath3D`, `Point3WithWidth`, `GCodeIR`) in test code use a `..` rest (`docs/21_data_defaults_and_fixtures.md`).
- Feature correctness: no in-scope target has `required-features` or a `#![cfg(feature` gate (grep 2026-11-28: none in `crates/slicer-gcode/{src,tests}`). A bare `-p slicer-gcode` run therefore builds every in-scope target. The dev-dependency `slicer-sdk` (features `test`, `property_testing`) pulls `slicer-core/host-algos` into the dev graph only. Bare `-p slicer-gcode` skips `property_gcode`, which is expected and out of scope.
- No guest feeds from this surface. `slicer-gcode` appears only as a `[dev-dependencies]` entry of `modules/core-modules/classic-perimeters/Cargo.toml`, and the guest fingerprint excludes dev-dependencies. `cargo xtask build-guests --check` is therefore not a gate here.

## Acceptance criteria

All commands run from the workspace root after `set -o pipefail; mkdir -p target`.

- **AC-1** `gcode_relative_extrusion_tdd` lists exactly `default_is_relative_m83`, `absolute_mode_when_flag_false`, `e_values_are_per_move_deltas`, `xyzf_unchanged_across_modes`, `delta_sum_matches_absolute_per_g92_block` and `absolute_mode_gcode_retract_emits_updated_absolute_e_position`, and all 6 pass. Check:
  - `cargo test -p slicer-gcode --test gcode_relative_extrusion_tdd -- --list 2>&1 | tee target/test-output.log` shows `6 tests`, and `! grep -q 'rejects_' target/test-output.log` succeeds.
  - `cargo test -p slicer-gcode --test gcode_relative_extrusion_tdd 2>&1 | tee target/test-output.log` reports `6 passed`.
- **AC-2** The other four DUP-GCODE retirements are gone and their survivors pass:
  - `cargo test -p slicer-gcode --test gcode_flavor_dialect_tdd 2>&1 | tee target/test-output.log` reports `10 passed`, and `! grep -q 'default_is_marlin' target/test-output.log` succeeds.
  - `cargo test -p slicer-gcode --test finalization_aware_travel_tdd 2>&1 | tee target/test-output.log` reports `4 passed`, and `! grep -q 'with_wipe_tower' target/test-output.log` succeeds.
  - `cargo test -p slicer-gcode --test m73 2>&1 | tee target/test-output.log` reports `5 passed`, and `! grep -q 'falls_back_to_first_density' target/test-output.log` succeeds.
  - `cargo test -p slicer-gcode --test thumbnail_formats_tdd 2>&1 | tee target/test-output.log` reports `28 passed`, and `! grep -q 'rendered_thumbnail_format_tag_png' target/test-output.log` succeeds.
- **AC-3** Each merged survivor keeps the union of cases. Each check is scoped to the survivor's own body, so dropping a merged case turns it red:
  - `awk '/^fn absolute_mode_when_flag_false\(/,/^}/' crates/slicer-gcode/tests/gcode_relative_extrusion_tdd.rs | grep -q '0.1, 0.2, 0.35'`
  - `awk '/^fn e_values_are_per_move_deltas\(/,/^}/' crates/slicer-gcode/tests/gcode_relative_extrusion_tdd.rs | grep -q 'as f32 \* 0.15'`
  - `awk '/^fn reconciliation_preserves_model_extrusion_entity_order\(/,/^}/' crates/slicer-gcode/tests/finalization_aware_travel_tdd.rs | grep -c 'ExtrusionRole::WipeTower'` prints at least `2` (the original fixture plus the merged `[OuterWall, WipeTower, OuterWall]` fixture).
- **AC-4** The feedrate tests drive the real emitter, and all 17 pass. `rg -c 'fn passes_distinct_feedrate_contract|fn max_moves_without_f' crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs` prints `2`. `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd 2>&1 | tee target/test-output.log` reports `17 passed`.
- **AC-5** The lib harness lists the crate-root `base_interface_role_maps_to_support_interface_marker` once, and no `emit::tests::` twin or version-getter test:
  - `cargo test -p slicer-gcode --lib -- --list 2>&1 | tee target/test-output.log` shows `29 tests`.
  - `! grep -qE 'emit::tests::(base_interface_role_maps_to_support_interface_marker|default_gcode_emitter_stores_slicer_version)' target/test-output.log` succeeds.
  - `cargo test -p slicer-gcode --lib -- base_interface_role_maps_to_support_interface_marker --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-6** The version survivor passes: `cargo test -p slicer-gcode --test gcode_emit_tdd -- emit_empty_layers_produces_minimal_gcode_ir --exact 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-7** The census key `slicer-gcode` equals the live `cargo metadata` test-target set (18 entries, `property_gcode` with `["property_testing"]`):
  ```
  cargo metadata --no-deps --format-version 1 | python -c "import json,sys; m=json.load(sys.stdin); c=json.load(open('docs/specs/test-quality-remediation-census.json')); k='slicer-gcode'; sys.exit(sorted((t['name'],t.get('required-features') or []) for p in m['packages'] if p['name']==k for t in p['targets'] if 'test' in t['kind'])!=sorted((e['target'],e['required']) for e in c[k]))"
  ```
- **AC-8** The plan §7 row is updated: `grep -E '^\| gcode \| done' docs/specs/test-quality-remediation-plan.md`.
- **AC-N1** The corruption control is live. `rejects_only_retract_speed` and `rejects_stale_f_window` each assert the predicate on real emitter output both before and after the `f`-clearing corruption. Run `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd -- rejects_ 2>&1 | tee target/test-output.log`; it reports `2 passed`.
- **AC-N2** The predicates are not vacuous.
  1. In a scratch edit that is not committed, make `passes_distinct_feedrate_contract` return `true` unconditionally.
  2. Run `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd -- rejects_only_retract_speed --exact 2>&1 | tee target/test-output.log`. It must report `1 failed`.
  3. Repeat with `max_moves_without_f` returning `0` unconditionally, running `rejects_stale_f_window --exact`. It must report `1 failed`.
  4. Restore the file and confirm the restore: `git diff --stat -- crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs` shows only the packet's intended edits, and AC-4 passes again.
- **AC-N3** The strengthened delta oracle rejects absolute emission.
  1. In a scratch edit that is not committed, switch the `e_values_are_per_move_deltas` serializer to `DefaultGCodeSerializer::with_extrusion_mode(false)`.
  2. Run `cargo test -p slicer-gcode --test gcode_relative_extrusion_tdd -- e_values_are_per_move_deltas --exact 2>&1 | tee target/test-output.log`. It must report `1 failed`.
  3. Restore the edit.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-gcode/tests/gcode_relative_extrusion_tdd.rs crates/slicer-gcode/tests/gcode_flavor_dialect_tdd.rs crates/slicer-gcode/tests/finalization_aware_travel_tdd.rs crates/slicer-gcode/tests/m73.rs crates/slicer-gcode/tests/thumbnail_formats_tdd.rs crates/slicer-gcode/tests/gcode_feedrate_emission_tdd.rs crates/slicer-gcode/src/emit.rs`: 0 unwaived findings (0 on HEAD, measured 2026-11-28)
- `set -o pipefail; cargo test -p slicer-gcode --no-fail-fast 2>&1 | tee target/test-output.log`. Reconcile the binary count against the 17 non-gated test targets plus the lib and doc-test binaries. `property_gcode` is skipped without `--features property_testing` and is out of scope.

## Docs impact

- `docs/specs/test-quality-remediation-plan.md` §7 `gcode` row (AC-8)
- `docs/specs/test-quality-remediation-census.json` `slicer-gcode` key (AC-7)
- No IR, WIT, schema or contract doc changes. The edits are test-only.

## Open questions

- [FWD] Gap, recorded and not fixed: `DefaultGCodeEmitter::slicer_version` has no non-test caller. After this packet no test calls it directly, and its value is covered only through `GCodeIR` metadata. Whether to keep the public getter is a production API decision, not this packet's.
- [FWD] If the 260-point zigzag in `rejects_stale_f_window` emits 200 `Move`s or fewer under `p189_no_simplification_config()`, increase the point count. Never lower the `> 200` threshold.
- [FWD] Gate calibration, for row #28: `check-test-quality --report` reports 0 findings on HEAD for the two scaffolding negatives in `gcode_feedrate_emission_tdd.rs`. The mechanical rules do not detect a predicate run over test-built input.
- [FWD] Seen in slice logs and not investigated: `machine-gcode-emit` logged `ERR_MALFORMED_LAYER_MARKER`. M73 lines between `;LAYER_CHANGE` and `;Z:` are the suspected cause.

## Deviations

User-directed ("leave no gaps"). These widen the Scope section:

- Deleted the uncalled production getter `DefaultGCodeEmitter::slicer_version` (`crates/slicer-gcode/src/emit.rs`), resolving the first Open-questions item. The field and the `GCodeIR` metadata value are unchanged.
- `crates/slicer-gcode/src/emit.rs` also carries one rustfmt-only hunk at the belt-header `splice`.
- Strengthened older weak tests in the in-scope files, adding and removing no `#[test]`:
  - `rejects_only_retract_speed` now has retract/unretract commands in its input.
  - `module_supplied_f_wins` supplies a non-default F.
  - `f_token_within_200_lines` runs over more than 200 moves. This supersedes the two-entity fixture that Feedrate predicates assumed; its per-`Move` check is unchanged.
  - The travel tests use distinct entity ids and pin exact travel moves. `brim_geometry_changes_first_model_travel_transition` is renamed to `skirt_geometry_changes_first_model_travel_transition`.
  - `order_lock_tool_rotation_preserves_block` locks a block spanning two tools.
  - `no_reflip_colpic` and `colpic_512_cap_dims` check the run stream against canonical encoding. They do not cover the missing header above.
  - `stealth_q_s_mirrors_p_r` and `xyzf_unchanged_across_modes` pin exact line counts.
  - `config_str_roundtrip` checks both directions.
  - `serialize_thumbnail_block_single_png_entry_framing` also pins `encode_base64` vectors.
  - Strictly implied asserts are removed.

User-directed production fixes after the packet commit. These supersede the Constraints "Test-only" bullet and add tests, so the AC roster counts above describe the packet commit only:

- Retract speed: `emit_from_reconciled_layers` converts `TravelRetract::speed` (mm/s) to mm/min through `retract_feedrate` (`crates/slicer-gcode/src/emit.rs`), rounding to whole mm/s as canonical `Extruder::retract_speed` does. A default slice emits `F1800`, previously `F30`. `GCodeCommand::Retract` / `Unretract` and the SDK builder now document their units. The tool-change retracts still hardcode `2400.0` mm/min.
- Brim travel: `reconcile_finalization_travel` adds a travel where each run of skirt or brim loops ends. It also no longer adds a travel to the model when a wipe tower prints next after the skirt.
- `belt_brim_lies_flat_on_the_belt_across_contact_layers` (`crates/slicer-runtime/tests/e2e/belt_acceptance_tdd.rs`) now counts only positioned moves as brim extrusions. With the brim-to-wall travel in place, the stationary unretract happens at the wall start, before the next `;TYPE:` label.
- ColPic: `crates/slicer-gcode/src/thumbnail_colpic.rs` is a port of canonical `ColPicEncode` and `ColPic_EncodeStr` (`Thumbnails.cpp`) with header, palette, tie order, padding, transparent background and truncating cap, one line per image, and `;gimage:` / `;simage:` per thumbnail. A temporary harness compiled the canonical functions and matched the port byte for byte on 10 images (8x8 to 512x512). `colpic_subsequent_chunk_uses_simage`, which pinned the chunked framing, is replaced by `colpic_later_thumbnails_use_simage`. Two deviations remain, listed in the module docs: no vertical flip, and over-cap images are resampled. No printer firmware was tested.
