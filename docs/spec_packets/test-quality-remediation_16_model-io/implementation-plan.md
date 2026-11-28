# Implementation Plan: model-io

Every edit is test-only. Every test command starts with `set -o pipefail; mkdir -p target` and tees to `target/test-output.log`. Read results from the log; never re-run a test to see more output.

Before Step 1, re-derive the baseline and record it in the packet's census table if it has drifted:
- the `grep -c '#\[test\]'` count of each touched file;
- the `-- --list` roster of `--lib` and of the `world_z_canonical_surface_tdd`, `threemf_project_settings_extraction_tdd`, `model_writer_roundtrip_tdd`, `threemf_writer_roundtrip_tdd`, `paint_studio_output_tdd` and `model_loader_tdd` targets;
- the `cargo metadata` test-target list.

Reconcile all three at the close. Do not touch `property_io`, `loader::property_tests`, `scad_*` or `selector_output_decodes`.

## Step 1: Merge the world-Z twins into the integration file

- Objective: one public-API home for `object_world_z_extent` that holds the union of both sides' cases.
- Surface:
  - `crates/slicer-model-io/tests/world_z_canonical_surface_tdd.rs`: add three tests built with the file's `make_object` helper. The inputs and tolerances come from the inline originals:
    - `rotation_about_x_collapses_world_z_extent_to_none`. Use a column-major matrix with `m[0] = 1`, `m[6] = 1`, `m[9] = -1` and `m[15] = 1`, and vertices at z 0 and 10. Assert `object_world_z_extent(&obj).is_none()`.
    - `z_scale_doubles_world_z_extent`. Use the identity with `m[10] = 2.0` and vertices at z 0 and 20. Assert `(0.0, 40.0)` within `1e-5`.
    - `empty_mesh_has_no_world_z_extent`. Use no vertices and the identity. Assert `is_none()`.
  - In the same file, change the module doc's acceptance line from `cargo test -p slicer-runtime --test world_z_canonical_surface_tdd` to `-p slicer-model-io`.
  - `crates/slicer-model-io/src/loader.rs` `mod tests`: delete the inline `make_object` helper and these six tests:
    - `object_world_z_extent_identity_matches_raw_vertices`
    - `object_world_z_extent_applies_translation`
    - `object_world_z_extent_applies_rotation_about_x`
    - `object_world_z_extent_applies_scale`
    - `object_world_z_extent_zero_matrix_treated_as_identity`
    - `object_world_z_extent_empty_mesh_is_none`

    Keep `identity_transform_diagonal`, the two `bounding_box_*` tests, `tetrahedron`, `assemble_object_computes_z_extent_and_sets_identity_transform` and `single_component_split_preserves_world_z_extent`.
- Verify: `cargo test -p slicer-model-io --test world_z_canonical_surface_tdd 2>&1 | tee target/test-output.log` reports `9 passed`. Then run the AC-N2 scratch mutation, check that the test fails, revert the mutation, and confirm the revert.
- Done when: AC-1 and AC-N2 hold.

## Step 2: Retire the inline project-settings fixture twins and pin exact values

- Objective: one `cube_4color.3mf` project-settings fixture test with exact oracles.
- Surface:
  - `crates/slicer-model-io/src/loader.rs` `mod tests`: delete `read_3mf_project_settings_returns_authored_palette`, `read_3mf_project_settings_extracts_thumbnails_key` and `read_3mf_project_settings_extracts_extruder_colour_independently`. Keep `parse_project_settings_json_extracts_filament_colour_as_list`.
  - `crates/slicer-model-io/tests/threemf_project_settings_extraction_tdd.rs` `cube_4color_fixture_extracts_full_palette_thumbnails_and_extruder_colour`:
    - Replace `items.len() == 1` with `assert_eq!` on `extruder_colour` equal to `ConfigValue::List(vec![ConfigValue::String("#018001".into())])`.
    - Replace `s.contains("x")` with `assert_eq!(s, "160x120/PNG")`.
    - Add `thumbnails_format == ConfigValue::String("PNG")`.
    - Keep the ordered palette assertion and its "orange first, red last" message, absorbed from the retired inline test.
    - Keep `assert!(path.exists(), ...)`.
- Verify: `cargo test -p slicer-model-io --test threemf_project_settings_extraction_tdd 2>&1 | tee target/test-output.log` reports `8 passed`. Then `cargo test -p slicer-model-io --lib 2>&1 | tee target/test-output.log` reports `6 passed`.
- Done when: AC-2 holds.

## Step 3: Fold the 3MF writer roundtrip and delete its target

- Objective: one bit-exact writer roundtrip test that covers both inputs.
- Surface:
  - `crates/slicer-model-io/tests/model_writer_roundtrip_tdd.rs`:
    - Add a `single_flat_triangle_mesh()` helper with the same input as the deleted `unit_triangle_mesh`: vertices (0,0,0), (10,0,0) and (0,10,0), `indices [0, 1, 2]`, id `"tri"` and `world_z_extent: Some((0.0, 0.0))`.
    - Restructure `roundtrip_single_solid_exact` to loop over labelled rows `("tetrahedron", single_tetra_mesh())` and `("flat_triangle", single_flat_triangle_mesh())`. Each row runs the existing tempfile `write_3mf` → `load_model` sequence and the existing exact object-count, vertex, index and AABB assertions. Every message carries the row label.
  - Delete `crates/slicer-model-io/tests/threemf_writer_roundtrip_tdd.rs`. The target is auto-discovered, so `Cargo.toml` is unchanged.
- Verify: `cargo test -p slicer-model-io --test model_writer_roundtrip_tdd 2>&1 | tee target/test-output.log` reports `5 passed`. Then confirm that `cargo metadata --no-deps --format-version 1` no longer lists `threemf_writer_roundtrip_tdd`.
- Done when: AC-3 holds.

## Step 4: Strengthen the studio paint-decoding test

- Objective: replace the success-only check with exact decoded outputs, and add a rejection control.
- Surface: `crates/slicer-model-io/tests/paint_studio_output_tdd.rs`.
  - Turn `paint_string_accepts_studio_output` into a table of `(label, hex, expected_count, expected_state)` rows. The six existing strings take the values from the packet's oracle table. For each row it asserts:
    - `strokes.len() == expected_count`;
    - every state equals `expected_state`;
    - for the four leaves, `strokes[0].0 == verts`;
    - every decoded vertex is inside the parent unit triangle (`x >= 0`, `y >= 0`, `x + y <= 1`, `z == 0`).
  - Add a comment above the table that records the nibble-walk derivation of the counts. It must not say "measured".
  - Add `paint_string_rejects_corrupted_studio_output`, which asserts `matches!(result, Err(ModelLoadError::PaintMetadata { .. }))` for two kinds of input:
    - each subdivided run with its first hex char removed;
    - `"4G"`.
  - Import `ModelLoadError` from `slicer_model_io::loader`.
- Verify: `cargo test -p slicer-model-io --test paint_studio_output_tdd 2>&1 | tee target/test-output.log` reports `2 passed`. Then run the AC-N1 scratch mutation, check that the test fails, revert the mutation, and confirm the revert.
- Done when: AC-4 and AC-N1 hold.

## Step 5: Replace the documented-gap stub and retire the empty compile witness

- Objective: real-file SupportEnforcer evidence in `model_loader_tdd`, plus a durable in-tree record of the remaining multi-layer gap.
- Surface: `crates/slicer-model-io/tests/model_loader_tdd.rs`.
  - Delete `pipeline_config_accepts_mesh_ir`.
  - Delete `support_enforcer_and_multi_layer_paint_from_real_3mf_fixture_documented_gap`, including its `#[test]`, its `#[ignore]` and its doc block.
  - Add `support_enforcer_paint_from_real_3mf_fixture` with the oracles from the packet's design notes. It loads `concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/bridge_support_enforcers.3mf")` and asserts `path.exists()`.
  - Precede it with a `// GAP:` comment block. Its first line must match `^// GAP: .*multi-layer`. It states that:
    - no in-tree real exported 3MF carries two or more paint channels;
    - the synthetic multi-layer arm is covered by `load_3mf_extracts_support_facets`;
    - restoring the real-file arm needs a fixture with, for example, `paint_supports` plus `paint_color` on one object;
    - the real-file SupportEnforcer arm is a BambuStudio export (`resources/bridge_support_enforcers.3mf`), which counts as the real exported-file arm the stub intended;
    - the gap is tracked in the plan §7 `model-io` row.
- Verify: `cargo test -p slicer-model-io --test model_loader_tdd 2>&1 | tee target/test-output.log` reports `44 passed` and `0 ignored`.
- Done when: AC-5 and AC-6 hold.

## Step 6: Census, ledger and gates

- Objective: record the wave.
- Surface:
  - `docs/specs/test-quality-remediation-census.json`: replace only the `slicer-model-io` key with the live `cargo metadata` test targets: 17 `{ "target", "required" }` entries, with `["property_testing"]` on `property_io` and `["scad"]` on `scad_model_ingest`. Keep the existing key order and formatting style.
  - `docs/specs/test-quality-remediation-plan.md` §7: replace the `| model-io | open | — | — | — | — |` row with one concise row:
    - State: `done`.
    - Retired/changed symbols: the survivor-map retirements, the three moved world-Z cases, the deleted `threemf_writer_roundtrip_tdd` target, and the new `paint_string_rejects_corrupted_studio_output` and `support_enforcer_paint_from_real_3mf_fixture`.
    - Surviving coverage: the survivor-map homes.
    - Validation: `cargo test -p slicer-model-io --no-fail-fast`.
    - Remaining gap: no real exported multi-layer paint 3MF fixture; tracked by the `// GAP:` block in `model_loader_tdd.rs`.
    - Also note WORLD-Z resolved (successors `bed_placement_tdd`, `printable_height_tdd`).
- Verify: run the AC-7, AC-8 and AC-9 commands, then the packet's Verification list.
- Done when: every AC holds and the Verification list is green, with the binary count reconciled to `--lib` plus the 15 non-gated targets.
