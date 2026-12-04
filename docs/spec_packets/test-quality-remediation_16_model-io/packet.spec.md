---
packet: test-quality-remediation_16_model-io
status: implemented
backlog_source: docs/specs/test-quality-remediation-plan.md (§5.3; queue row #16; model-io/DUP-MODEL, model-io/PAINT, model-io/RETIRE; WORLD-Z resolved)
---

# slicer-model-io test-quality wave

## Goal

Every slicer-model-io test that §5.3 names either proves something a plausible production defect would break or is retired with a named survivor. The world-Z, project-settings and writer-roundtrip twins each collapse to one home that holds the union of their cases, and the ignored documented-gap stub is replaced by a real-fixture test.

## Why

The §5.3 audit flagged four kinds of problem in `crates/slicer-model-io`:

- **Inline/integration twins.** `object_world_z_extent` is tested both in `crates/slicer-model-io/tests/world_z_canonical_surface_tdd.rs` and in the inline `#[cfg(test)] mod tests` of `crates/slicer-model-io/src/loader.rs`. Three cases are duplicated and each side holds three cases the other lacks. The `cube_4color.3mf` project-settings fixture is read by three inline tests and by one integration test that asserts the same keys. `threemf_writer_roundtrip_tdd` checks only a triangle count that `roundtrip_single_solid_exact` already checks bit-exactly.
- **A success-only oracle.** `paint_string_accepts_studio_output` asserts only `is_ok()`. A decoder that returns `Ok(vec![])` or misreads every state passes it.
- **An ignored empty stub.** `support_enforcer_and_multi_layer_paint_from_real_3mf_fixture_documented_gap` has an empty body, is `#[ignore]`d, and points at a packet-89 closure log that no longer exists.
- **A compile witness that witnesses nothing.** `pipeline_config_accepts_mesh_ir` never names `PipelineConfig`. It loads an STL and calls `Arc::new`, which accepts any type.

All edits are test-only and live in one crate, so this is one wave packet (plan §4). The OpenSCAD line (PR #12, merge `fd9d5463`, an ancestor of HEAD) rewrote `loader.rs`, `bed_placement_tdd.rs`, `model_loader_tdd.rs` and `Cargo.toml`. Every item below was re-grounded against the post-merge tree.

## Scope

- In: the test code in these files:
  - `crates/slicer-model-io/tests/world_z_canonical_surface_tdd.rs`
  - the `#[cfg(test)] mod tests` in `crates/slicer-model-io/src/loader.rs`
  - `crates/slicer-model-io/tests/threemf_project_settings_extraction_tdd.rs`
  - `crates/slicer-model-io/tests/model_writer_roundtrip_tdd.rs`
  - `crates/slicer-model-io/tests/threemf_writer_roundtrip_tdd.rs` (deleted)
  - `crates/slicer-model-io/tests/paint_studio_output_tdd.rs`
  - `crates/slicer-model-io/tests/model_loader_tdd.rs`
- In: the `slicer-model-io` key of `docs/specs/test-quality-remediation-census.json` and the `model-io` row of plan §7.
- Out: all production code in `crates/slicer-model-io/src/**`, including `object_world_z_extent`, `decode_paint_hex_strokes`, `read_3mf_project_settings`, `write_3mf` and `place_bare_mesh_on_bed`.
- Out: the `property_io` target (`required-features = ["property_testing"]`) and the `#[cfg(test)] #[cfg(feature = "property_testing")] mod property_tests` in `loader.rs`. Both are owned by the proptest program and must not be edited.
- Out: `scad_model_ingest` (`required-features = ["scad"]`) and `scad_ingest_feature_contract`. They are not §5.3 items.
- Out: `selector_output_decodes`. It is the packet-61 sibling of `paint_studio_output_tdd` and already has exact state oracles. It is listed only as a survivor.
- Out: the silent `eprintln!("SKIP: ...")` + `return` on a missing `bridge_support_enforcers.3mf` in `crates/slicer-model-io/tests/threemf_sidecar_classification_tdd.rs`. It is not a §5.3 item and is recorded as a follow-up (Open questions).
- Out: `stl_roundtrip_tdd` and `obj_roundtrip_tdd`. Despite their names they test the loader only, not the writer.

## Depends on

None. Rows #1–#15 export no symbols that this packet consumes.

## Design notes

### Item dispositions

Each disposition below was grounded against the tree on 2026-11-28, after the `fd9d5463` merge.

| Plan item | Disposition | Evidence / action |
|---|---|---|
| WORLD-Z (locate successors; floor policy) | RESOLVED: KEEP, evidence only | `rg` finds no `identity_object_at_z_zero_passes`, `object_above_floor_is_valid` or `large_negative_z_translation_is_rejected` anywhere under `crates/`, `modules/` or `xtask/`. No below-floor rejection exists. `place_bare_mesh_on_bed` (`crates/slicer-model-io/src/loader.rs`) lifts bare meshes per `docs/08_coordinate_system.md` §Bed Placement (Normative). The successors are `bed_placement_tdd` (12 tests) and `printable_height_tdd` (8 tests, the over-height rejection policy). No edit. |
| DUP-MODEL world-Z twins | FIX: merge as a union into the integration file | Twins: identity (`identity_transform_world_z_equals_vertex_z` ↔ inline `object_world_z_extent_identity_matches_raw_vertices`), +Z translation (`z_translation_shifts_world_z_extent` ↔ inline `object_world_z_extent_applies_translation`), and zero matrix (`zero_matrix_treated_as_identity_canonical_surface` ↔ inline `object_world_z_extent_zero_matrix_treated_as_identity`). Only the inline side has rotation-about-X → `None`, Z scale ×2 and empty mesh → `None`. Only the integration side has negative translation, the 11-vertex span and XY-only translation. `object_world_z_extent` is `pub` and reads only `mesh` and `transform`, so every inline case can move to the public-API home. The inline `make_object` helper is used only by these six tests and goes with them. |
| DUP-MODEL `threemf_project_settings_extraction_tdd.rs` fixture-skippable duplicate | FIX: "skippable" FALSIFIED; duplicate merged | No test skips on a missing fixture. `cube_4color_fixture_extracts_full_palette_thumbnails_and_extruder_colour` and all three inline fixture tests `assert!(path.exists(), ...)`. The duplication is real. The inline `read_3mf_project_settings_returns_authored_palette`, `read_3mf_project_settings_extracts_thumbnails_key` and `read_3mf_project_settings_extracts_extruder_colour_independently` read the same `resources/cube_4color.3mf` through the same `pub fn read_3mf_project_settings` as the integration test. Retire the three inline tests. Strengthen the integration survivor with the exact values read from the fixture's `Metadata/project_settings.config`: `thumbnails == "160x120/PNG"` (was `contains("x")`), `thumbnails_format == "PNG"`, and `extruder_colour == List[String("#018001")]` (was `len() == 1`). Keep the palette order pin. The inline `parse_project_settings_json_extracts_filament_colour_as_list` stays. It is the only test of the private `parse_project_settings_json` with native `Int`/`Float`/`Bool` JSON values. |
| DUP-MODEL writer roundtrip consolidation | FIX: fold and delete target | `threemf_writer_roundtrip_preserves_triangle_count` asserts `reloaded_triangles == 1`, which `roundtrip_single_solid_exact` subsumes with bit-exact vertex/index equality. It also writes to a fixed shared path (`std::env::temp_dir().join("slicer_model_io_p81_roundtrip.3mf")`). Its one distinct input is a flat single triangle (10 mm legs, `world_z_extent: Some((0.0, 0.0))`). Fold that input into `roundtrip_single_solid_exact` as a second labelled row under the same bit-exact assertions, then delete `crates/slicer-model-io/tests/threemf_writer_roundtrip_tdd.rs`. The target is auto-discovered, so `Cargo.toml` needs no change. |
| DUP-MODEL `paint_studio_output_tdd.rs` strengthening | FIX | See the oracle table below. |
| PAINT documented-gap stub | FIX: implement one half, track the other | Half 1, the real-file SupportEnforcer arm, is now implementable. `resources/bridge_support_enforcers.3mf` is a BambuStudio 02.06.00.51 export (`Application` metadata) whose build object 7 (`3D/Objects/bridge.obj_3.model`, 28 triangles) carries `paint_supports` on 2 triangles. Replace the stub with `support_enforcer_paint_from_real_3mf_fixture`, with oracles below. Half 2, multi-layer paint (≥ 2 layers) from a *real* exported file, still has no fixture: every in-tree `.3mf` carries at most one paint channel. Its synthetic coverage is `load_3mf_extracts_support_facets`, which asserts `paint_data.layers.len() == 2`. The durable tracker for the real-file gap is a `// GAP:` comment block above the new test plus the plan §7 `model-io` row's Remaining-gap cell. |
| RETIRE `pipeline_config_accepts_mesh_ir` (verify compile witness first) | KEEP-review verdict: retire | Compile witness verified empty. The body never names `PipelineConfig` (which lives in `crates/pnp-cli`), and `std::sync::Arc::new` has no trait bounds, so it compiles for every `MeshIR` shape. The production witness of `Arc<MeshIR>` is the `mesh_ir: Arc<MeshIR>` field that `Blackboard::new` takes in `crates/slicer-runtime/src/blackboard.rs`. Survivors are `load_stl_binary_cube` (same `binary_stl_cube_file` input, exact `objects.len() == 1`, 36 indices, 8 vertices) and `load_model_produces_mesh_ir`. |

### `paint_studio_output_tdd.rs` oracles

The expected values come from an independent re-implementation of the nibble-tree walk (a throwaway script, not the production decoder), following the TriangleSelector format documented on `decode_paint_hex_state` and `parse_nibbles` (`crates/slicer-model-io/src/loader.rs`). The hex is reversed into nibbles. A nibble with `split == nibble & 3 == 0` is a leaf with state `nibble >> 2`, or, when that value is 3, `next_nibble + 3`. Otherwise it has `split + 1` children. State-0 leaves are not emitted. The walk was cross-checked against `selector_output_decodes`'s pinned `"481CDC3"` → states `{1, 2, 4, 16}`, which it reproduces. On `bridge_support_enforcers.3mf` it gives 3 924 + 4 975 = 8 899 state-1 leaves, drops no degenerate leaf, and consumes every nibble of both strings, which confirms the parse. Leaf counts do not depend on child order or `special_side`. The runtime test `paint_channel_supports_strokes_reach_consumer` asserts only `> 0` and is not evidence for this pin.

| Input hex | Expected strokes | Expected states |
|---|---|---|
| `"4"` | 1, verts == input verts | `[1]` |
| `"8"` | 1, verts == input verts | `[2]` |
| `"0C"` | 1, verts == input verts | `[3]` |
| `"1C"` | 1, verts == input verts | `[4]` |
| the 43-char `"040446400A20…0AA"` run | 15 | all `1` |
| the 149-char `"00044434443…00033"` run | 49 | all `1` |

`paint_string_accepts_studio_output` keeps all six strings. For each one it asserts the exact stroke count and state list, and that every decoded vertex lies inside the parent unit triangle (`x >= 0`, `y >= 0`, `x + y <= 1`, `z == 0`). That containment check is independent of the decoder. A new `paint_string_rejects_corrupted_studio_output` asserts `Err(ModelLoadError::PaintMetadata { .. })` in two cases. The first drops the first hex char of each subdivided run, which is the last nibble of the stream; the independent walk hits end-of-stream for both runs. The second replaces a char with `G`. A trailing-garbage control is deliberately not added. `walk_triangle_selector_strokes` does not require the whole stream to be consumed, so such a control would pin an unspecified behaviour.

### `support_enforcer_paint_from_real_3mf_fixture` oracles

The test loads `resources/bridge_support_enforcers.3mf` through `slicer_model_io::loader::load_model`, and `assert!`s that the fixture exists, with no skip. It then asserts:

- `objects.len() == 3`, and exactly one object has `paint_data.is_some()`.
- That object's `paint_data.layers` is exactly one `PaintSemantic::SupportEnforcer` layer. No `SupportBlocker` layer exists, because no `paint_supports` string contains a state-2 leaf.
- `facet_values.len()` equals that object's `mesh.indices.len() / 3`, and exactly 2 entries are `Some(PaintValue::Flag(true))`. That is the count of `paint_supports` attributes in `bridge.obj_3.model`.
- `strokes.len() == 8899`. The independent walk gives 3 924 state-1 leaves in the first string and 4 975 in the second. Every stroke has `semantic == SupportEnforcer` and `value == Flag(true)`.

### Survivor map (every retirement)

| Retired / merged test | File | Surviving coverage |
|---|---|---|
| inline `object_world_z_extent_identity_matches_raw_vertices` | `src/loader.rs` | `identity_transform_world_z_equals_vertex_z`, `full_vertex_span_covered_by_world_z_extent` (`world_z_canonical_surface_tdd`) |
| inline `object_world_z_extent_applies_translation` | `src/loader.rs` | `z_translation_shifts_world_z_extent`, `negative_z_translation_gives_negative_world_z` |
| inline `object_world_z_extent_zero_matrix_treated_as_identity` | `src/loader.rs` | `zero_matrix_treated_as_identity_canonical_surface` |
| inline `object_world_z_extent_applies_rotation_about_x`, `_applies_scale`, `_empty_mesh_is_none` | `src/loader.rs` | moved verbatim in intent to `world_z_canonical_surface_tdd` as `rotation_about_x_collapses_world_z_extent_to_none`, `z_scale_doubles_world_z_extent`, `empty_mesh_has_no_world_z_extent` (same inputs, same `1e-5` tolerance) |
| inline `read_3mf_project_settings_returns_authored_palette`, `_extracts_thumbnails_key`, `_extracts_extruder_colour_independently` | `src/loader.rs` | strengthened `cube_4color_fixture_extracts_full_palette_thumbnails_and_extruder_colour` (`threemf_project_settings_extraction_tdd`); `extract_extruder_colour_independently`, `extracts_thumbnails_key_as_string` |
| `threemf_writer_roundtrip_preserves_triangle_count` (whole target) | `tests/threemf_writer_roundtrip_tdd.rs` | `roundtrip_single_solid_exact` flat-triangle row (`model_writer_roundtrip_tdd`) |
| `pipeline_config_accepts_mesh_ir` | `tests/model_loader_tdd.rs` | `load_stl_binary_cube`, `load_model_produces_mesh_ir` |
| `support_enforcer_and_multi_layer_paint_from_real_3mf_fixture_documented_gap` (ignored stub) | `tests/model_loader_tdd.rs` | `support_enforcer_paint_from_real_3mf_fixture` (real-file arm); `load_3mf_extracts_support_facets` (synthetic multi-layer arm); real-file multi-layer gap → `// GAP:` block + §7 row |

The proptest-owned `property_io` (H-IO-EXTENT) also covers `object_world_z_extent`, but nothing in this packet relies on it, because it is feature-gated.

### Census (before → after)

The counts were derived on 2026-11-28. The implementer must re-derive them first.

- **Targets.** `cargo metadata` lists 18 `slicer-model-io` test targets. The committed census key lists 13 and is missing `layer_config_ranges_tdd`, `printable_height_tdd`, `property_io` (`["property_testing"]`), `scad_ingest_feature_contract` and `scad_model_ingest` (`["scad"]`). After this packet the key lists the 17 live targets with their `required-features`. `threemf_writer_roundtrip_tdd` is removed.
- **Per edited file**, shown as `grep -c '#\[test\]'` / registered `-- --list` entries under default features:

  | File | Before | After |
  |---|---|---|
  | `tests/world_z_canonical_surface_tdd.rs` | 6 / 6 | 9 / 9 |
  | `src/loader.rs` (lib) | 17 / 15 (2 are `property_tests`, not compiled by default) | 8 / 6 |
  | `tests/threemf_project_settings_extraction_tdd.rs` | 8 / 8 | 8 / 8 |
  | `tests/model_writer_roundtrip_tdd.rs` | 5 / 5 | 5 / 5 |
  | `tests/threemf_writer_roundtrip_tdd.rs` | 1 / 1 | deleted |
  | `tests/paint_studio_output_tdd.rs` | 1 / 1 | 2 / 2 |
  | `tests/model_loader_tdd.rs` | 45 / 45 | 44 / 44 |

### Constraints

- Test-only. Any production defect found while implementing, for example a decoded count that differs from the independent-walk oracle, becomes an Open-question follow-up and the test stays red. Never adopt the measured value as the oracle.
- No tolerance is loosened. The world-Z cases keep `1e-5` (and `1e-4` for the 11-vertex span), and the roundtrip keeps exact `assert_eq!` on `f32`.
- `property_io`, `loader::property_tests`, `scad_*` and `selector_output_decodes` are not edited.
- `slicer-model-io` is a dev-dependency of `slicer-core` and a normal dependency of no guest, so no guest fingerprint changes and `cargo xtask build-guests --check` is not a gate.

## Acceptance criteria

All commands run from the workspace root after `set -o pipefail; mkdir -p target`.

- **AC-1** The world-Z union lives in one home. `world_z_canonical_surface_tdd` reports `9 passed`, and its `--list` includes `rotation_about_x_collapses_world_z_extent_to_none`, `z_scale_doubles_world_z_extent` and `empty_mesh_has_no_world_z_extent`. `cargo test -p slicer-model-io --test world_z_canonical_surface_tdd 2>&1 | tee target/test-output.log`. No inline twin remains: `cargo test -p slicer-model-io --lib -- --list 2>&1 | tee target/test-output.log`, then `! grep -q 'object_world_z_extent_' target/test-output.log`.
- **AC-2** The inline fixture twins are gone and the survivor pins exact values. `! grep -qE 'read_3mf_project_settings_(returns_authored_palette|extracts_thumbnails_key|extracts_extruder_colour_independently): test' target/test-output.log` passes on the AC-1 lib `--list` log. `parse_project_settings_json_extracts_filament_colour_as_list` is still listed there. `cargo test -p slicer-model-io --test threemf_project_settings_extraction_tdd -- cube_4color_fixture_extracts_full_palette_thumbnails_and_extruder_colour --exact 2>&1 | tee target/test-output.log` reports `1 passed`. `rg -q '"160x120/PNG"' crates/slicer-model-io/tests/threemf_project_settings_extraction_tdd.rs` and `rg -q '#018001' crates/slicer-model-io/tests/threemf_project_settings_extraction_tdd.rs` both succeed.
- **AC-3** The writer roundtrip is folded. `crates/slicer-model-io/tests/threemf_writer_roundtrip_tdd.rs` does not exist, and `cargo metadata --no-deps --format-version 1` lists no `threemf_writer_roundtrip_tdd` target. `cargo test -p slicer-model-io --test model_writer_roundtrip_tdd -- roundtrip_single_solid_exact --exact 2>&1 | tee target/test-output.log` reports `1 passed`, and the test iterates a row whose input has 3 vertices and `indices == [0, 1, 2]`.
- **AC-4** Paint decoding is pinned. `cargo test -p slicer-model-io --test paint_studio_output_tdd 2>&1 | tee target/test-output.log` reports `2 passed`, `paint_string_accepts_studio_output` and `paint_string_rejects_corrupted_studio_output`. The first asserts the per-string stroke counts `1, 1, 1, 1, 15, 49` and states from the oracle table. The second matches `ModelLoadError::PaintMetadata`.
- **AC-5** The documented-gap stub is replaced by real evidence. `cargo test -p slicer-model-io --test model_loader_tdd -- --list 2>&1 | tee target/test-output.log` shows 44 entries, includes `support_enforcer_paint_from_real_3mf_fixture`, and contains neither `pipeline_config_accepts_mesh_ir` nor `documented_gap`. `cargo test -p slicer-model-io --test model_loader_tdd -- support_enforcer_paint_from_real_3mf_fixture --exact 2>&1 | tee target/test-output.log` reports `1 passed` and `0 ignored`. `rg -q '8899' crates/slicer-model-io/tests/model_loader_tdd.rs`, and the `// GAP:` block naming the missing real multi-layer fixture is present: `rg -q '^// GAP: .*multi-layer' crates/slicer-model-io/tests/model_loader_tdd.rs`. `! rg -q '#\[ignore' crates/slicer-model-io/tests/model_loader_tdd.rs`.
- **AC-6** The survivors still pass. Run these and read each result from the log:
  - `cargo test -p slicer-model-io --test model_loader_tdd -- load_stl_binary_cube load_model_produces_mesh_ir load_3mf_extracts_support_facets 2>&1 | tee target/test-output.log` reports `3 passed`.
  - `cargo test -p slicer-model-io --test selector_output_decodes 2>&1 | tee target/test-output.log` reports `1 passed`.
  - `cargo test -p slicer-model-io --test bed_placement_tdd 2>&1 | tee target/test-output.log` reports `12 passed`.
  - `cargo test -p slicer-model-io --test printable_height_tdd 2>&1 | tee target/test-output.log` reports `8 passed`.
- **AC-7** The census key `slicer-model-io` equals the live `cargo metadata` test-target set: 17 entries, with `["property_testing"]` on `property_io` and `["scad"]` on `scad_model_ingest`. `cargo metadata --no-deps --format-version 1 | python -c "import json,sys; m=json.load(sys.stdin); live=sorted((t['name'],t.get('required-features') or []) for p in m['packages'] if p['name']=='slicer-model-io' for t in p['targets'] if 'test' in t['kind']); c=sorted((e['target'],e['required']) for e in json.load(open('docs/specs/test-quality-remediation-census.json'))['slicer-model-io']); sys.exit(live!=c or len(live)!=17)"`
- **AC-8** The plan §7 `model-io` row is updated: `grep -E '^\| model-io \| done' docs/specs/test-quality-remediation-plan.md`
- **AC-9** The proptest-owned surfaces are untouched: `git diff --quiet HEAD -- crates/slicer-model-io/tests/property_io.rs crates/slicer-model-io/tests/scad_model_ingest.rs crates/slicer-model-io/tests/scad_ingest_feature_contract.rs crates/slicer-model-io/tests/selector_output_decodes.rs crates/slicer-model-io/Cargo.toml`. In `git diff -U0 HEAD -- crates/slicer-model-io/src/loader.rs`, every hunk lies inside `mod tests`: `! git diff -U0 HEAD -- crates/slicer-model-io/src/loader.rs | grep -E '^[-+].*(property_tests|proptest|fn object_world_z_extent\(|fn decode_paint_hex_strokes)'`.
- **AC-N1** The strengthened paint oracle rejects a misread extended state. As a scratch edit that is not committed, change `ext + 3` to `ext + 2` in `walk_triangle_selector_strokes` (`crates/slicer-model-io/src/loader.rs`). `cargo test -p slicer-model-io --test paint_studio_output_tdd 2>&1 | tee target/test-output.log` must report `paint_string_accepts_studio_output` FAILED, because `"0C"` and `"1C"` decode to 2 and 3. The pre-packet `is_ok()` test would pass under this mutation. Revert the edit, then confirm: `! git diff -U0 HEAD -- crates/slicer-model-io/src/loader.rs | grep -q 'ext + 2'`.
- **AC-N2** The migrated scale case executes in its new home. As a scratch edit that is not committed, change `m[10] * z` to `z` in `object_world_z_extent`. `cargo test -p slicer-model-io --test world_z_canonical_surface_tdd -- z_scale_doubles_world_z_extent --exact 2>&1 | tee target/test-output.log` must report `1 failed`. Revert, then confirm: `! git diff -U0 HEAD -- crates/slicer-model-io/src/loader.rs | grep -qE '^[-+].*m\[10\]'`.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report crates/slicer-model-io/src/loader.rs crates/slicer-model-io/tests/world_z_canonical_surface_tdd.rs crates/slicer-model-io/tests/threemf_project_settings_extraction_tdd.rs crates/slicer-model-io/tests/model_writer_roundtrip_tdd.rs crates/slicer-model-io/tests/paint_studio_output_tdd.rs crates/slicer-model-io/tests/model_loader_tdd.rs`: 0 unwaived findings
- `set -o pipefail; cargo test -p slicer-model-io --no-fail-fast 2>&1 | tee target/test-output.log`. This covers `--lib` and the 15 non-gated test targets (17 live minus `property_io` and `scad_model_ingest`), plus doc-tests. Reconcile the binary count against that figure. A drop means a target went missing.

## Docs impact

- `docs/specs/test-quality-remediation-plan.md` §7 `model-io` row (AC-8).
- `docs/specs/test-quality-remediation-census.json` `slicer-model-io` key (AC-7).
- No IR, WIT or contract doc changes, because the edits are test-only.

## Open questions

- [FWD] If any decoded count in AC-4 or AC-5 differs from the independent-walk oracle (for example because `is_degenerate_triangle` drops a leaf on this geometry), stop. Record the measured value and the leaf, and raise it as a finding. Do not replace the oracle with the measured number.
- [FWD] If an AC-N mutation does not fail its target test, the oracle is wrong. Redesign the assertion; never weaken the mutation.
- [FWD] Follow-up outside this packet: the silent skip on a missing `bridge_support_enforcers.3mf` in `crates/slicer-model-io/tests/threemf_sidecar_classification_tdd.rs` (the `eprintln!("SKIP: ...")` + `return` branch) is a silent-fixture-skip pattern. Hand it to a later model-io pass or to #28's census reconciliation.
- [FWD] If the team wants a GitHub issue rather than the in-file `// GAP:` block plus the §7 row as the tracker for the real multi-layer fixture, filing it is a user action outside this packet.

## Deviations

Additions from implementation and closure review:

- The `// GAP:` block and the §7 `model-io` row also record that no real-file test reaches the SupportBlocker arm, which the retired stub's intent included.
- `support_enforcer_paint_from_real_3mf_fixture` also asserts that every facet other than the two enforced ones is `None`.

User-directed gap fixes after closure. These widen the Scope section, including one production deletion:

- `paint_string_accepts_studio_output` now pins every leaf position of the six strings, and the new `paint_split_children_follow_canonical_layout` pins each split shape. Expected values come from canonical `TriangleSelector::deserialize` and `perform_split` (`TriangleSelector.cpp`). They replace the containment check. `paint_studio_output_tdd` now reports 3 tests, not the 2 in AC-4 and the census table.
- Silent fixture skips are now hard asserts: four in `crates/slicer-model-io/tests/threemf_sidecar_classification_tdd.rs` and two in `crates/slicer-model-io/tests/mod_cilindrical_modifier_infill_density_tdd.rs`. This resolves the silent-skip item under Open questions, which named only one of the six.
- Deleted the uncalled production function `object_world_z_extent_from_mesh_and_transform` (`crates/slicer-model-io/src/loader.rs`), so AC-9's clause that every `loader.rs` hunk lies inside `mod tests` no longer holds for that one hunk.
- Leaf states 18 and above now read the second extension nibble in both TriangleSelector walkers (`read_leaf_state`, `crates/slicer-model-io/src/loader.rs`), matching canonical `TriangleSelector::deserialize` (`TriangleSelector.cpp`). Covered by `paint_extended_states_read_the_second_nibble` and the inline `decode_paint_hex_state_reads_second_extension_nibble`. `paint_studio_output_tdd` now reports 4 tests and the lib target 7.
- Gate rule R3 (`xtask/src/check_test_quality.rs`) now also flags a log-then-`return` or log-then-`continue` fixture skip.
- `paint_color` accepts states 1-32 (canonical `EnforcerBlockerType::ExtruderMax`) in place of 1-16, and rejects any subdivision leaf above 32 (`decode_paint_color_state`). `docs/02_ir_schemas.md` is updated.
- Stroke emission for `paint_color` now keys on the root node being split (`is_subdivided`) instead of the value being longer than two characters, so a whole facet in state 18+ emits no stroke.
- `dominant_paint_state` resolves equally common states to the lowest; it previously followed `HashMap` iteration order.
- Outside this crate: `wipe-tower`'s feature-gated `property_tests.rs` compiles again, and the six R3 findings plus the neighbouring skips in those `slicer-runtime` test files are hard asserts.
- User-directed `wipe-tower` change: every tool change now visits the tower with `max(filament_minimal_purge_on_wipe_tower, planned - flush-into)` (`WipeTower::effective_purge_volume`), matching canonical `Print::_make_wipe_tower` and `WipeTower2`. The zero-volume early return from commit `a501b234` is gone, and so is that commit's flush-into exemption in the emitter's `MissingToolchangePurge` guard (`crates/slicer-gcode/src/emit.rs`). The default minimum of 15 mm^3 also raises purges that were smaller without flush-into.
