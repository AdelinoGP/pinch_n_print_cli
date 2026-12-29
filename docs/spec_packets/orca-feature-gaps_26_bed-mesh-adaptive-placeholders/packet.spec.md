---
status: implemented
packet: orca-feature-gaps_26_bed-mesh-adaptive-placeholders
legacy_id: 280-bed-mesh-adaptive-placeholders (P46)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/53-author-packet-p46-printer-machine-bed-mesh-emitter.md (wayfinder ticket 53)
context_cost_estimate: M
---

# Packet Contract: orca-feature-gaps_26_bed-mesh-adaptive-placeholders

## Goal

Make the machine-gcode-emit post-pass compute conservative adaptive bed-mesh bounds, probe counts, and algorithm placeholders from its emitted moves while retaining the four canonical printer/machine settings as typed module inputs.

## Scope Boundaries

This packet owns `adaptive_bed_mesh_margin`, `bed_mesh_max`, `bed_mesh_min`, and `bed_mesh_probe_distance` in `machine-gcode-emit`, plus the derived scalar site variables consumed by machine-start-G-code substitution. It does not add host keys, WIT/IR fields, a new module, or serializer padding; canonical first-layer-hull behavior is recorded where this post-pass seam necessarily diverges.

## Prerequisites and Blockers

- Depends on the existing machine-gcode-emit `ConfigView`, `GCodeCommand::Move`, and single-pass placeholder substitution.
- Unblocks ticket 53's P46 packet-authoring closure and machine-start-G-code bed-mesh templates.
- Activation blockers: none; status remains `draft` until explicitly activated.

## Acceptance Criteria

- **AC-1. Given** canonical defaults (`bed_mesh_min=(-99999,-99999)`, `bed_mesh_max=(99999,99999)`, `bed_mesh_probe_distance=(50,50)`, `adaptive_bed_mesh_margin=0`), **when** two otherwise-identical streams use a small and a large XY `Move` bounding box, **then** each adaptive bound follows its stream, and the larger box has probe counts no smaller than the small box with algorithm selected from the product. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd defaults_small_large_bbox 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-2. Given** a nonzero `adaptive_bed_mesh_margin`, **when** the post-pass computes placeholders, **then** each unclamped adaptive min is reduced and max increased by exactly the margin in mm. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd margin_expands_bounds 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-3. Given** explicit `bed_mesh_min` and `bed_mesh_max`, **when** the moved bounding box plus margin exceeds them, **then** `adaptive_bed_mesh_min_{x,y}` and `adaptive_bed_mesh_max_{x,y}` are clamped independently to those configured limits. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd configured_bounds_clamp 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-4. Given** either probe-distance component below `1.0` mm, **when** probe counts are computed, **then** the component is floored to `1.0` before `ceil(size / distance) + 1`, and each axis remains at least `3`. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd probe_distance_floor 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-5. Given** probe-count products on both sides of `6`, **when** placeholders are emitted, **then** product `<= 6` selects `lagrange` and product `> 6` selects `bicubic`, with `bed_mesh_probe_count_x` and `_y` exposing the exact integer counts. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd algorithm_boundary 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-6. Given** `gcode_flavor=klipper` in `ConfigView`, or no flavor key, **when** counts are computed, **then** Klipper counts are raised to at least `4` per axis while an absent flavor uses the non-Klipper/Marlin behavior without failing substitution. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd klipper_and_missing_flavor 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-7. Given** `machine_start_gcode` contains `[adaptive_bed_mesh_min_x]`, `[adaptive_bed_mesh_min_y]`, `[adaptive_bed_mesh_max_x]`, `[adaptive_bed_mesh_max_y]`, `[bed_mesh_probe_count_x]`, `[bed_mesh_probe_count_y]`, and `[bed_mesh_algo]`, **when** the post-pass runs, **then** every token resolves to its derived value and no unresolved-key warning is produced. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd template_substitution_end_to_end 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-8. Given** ADR-0050 §2 pins the placeholder domain as manifest keys plus alias only, **when** this packet lands its module site-variable escape, **then** `docs/DEVIATION_LOG.md` contains row `D-280-ADR-0050-AMENDED` and `docs/adr/0050-custom-gcode-architecture.md` contains an `## Amendment — <date> (packet 280)` section quoting the contested "exactly" sentence verbatim. | `rg -q 'ADR-0050-AMENDED' docs/DEVIATION_LOG.md && rg -q 'Amendment.*packet 280' docs/adr/0050-custom-gcode-architecture.md && echo PASS || echo FAIL`

## Negative Test Cases

- **AC-N1. Given** a manifest value for any point input that is not a two-element float-list, **when** `machine-gcode-emit` resolves configuration, **then** it rejects with `TypeMismatch`; a negative probe distance is likewise rejected by the declared minimum. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd malformed_point_type_rejected 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-N2. Given** map Authoring rule 2, **when** this packet is implemented, **then** `crates/slicer-gcode/src/serialize.rs` and `ORCA_CONFIG_PADDING` have no diff or new bed-mesh serialization row. | `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd no_serialize_padding_change 2>&1 | tee target/test-output.log | grep -E '^test result'`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd 2>&1 | tee target/test-output.log | grep -E '^test result'`

## Authoritative Docs

- `docs/01_system_architecture.md` - targeted `PostPass::GCodeEmit` and module-site-variable sections.
- `docs/03_wit_and_manifest.md` - delegated `[config.schema]`, float-list, and `ConfigView` summary.
- `docs/08_coordinate_system.md` - targeted mm/internal-unit checklist.
- `docs/specs/orca-feature-gap/map.md` - Authoring rules 1-6 and owner derivation.
- `docs/ORCASLICER_ATTRIBUTION.md` - header obligation only if a new translated Rust source is created.

## Doc Impact Statement (Required)

- `docs/15_config_keys_reference.md` - regenerate from the module manifest; verify with `rg -q 'adaptive_bed_mesh_margin' docs/15_config_keys_reference.md && rg -q 'bed_mesh_probe_distance' docs/15_config_keys_reference.md`.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` - annotate all four keys as Tier B, owner `machine-gcode-emit`; verify with `rg -q 'adaptive_bed_mesh_margin.*machine-gcode-emit' docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md`.
- `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` - annotate P46 as packet 280 with four retained keys; verify with `rg -q 'P46.*280' docs/specs/orca-feature-gap/issues/05-asset-packet-list.md`.
- `docs/DEVIATION_LOG.md` - one new row `D-280-ADR-0050-AMENDED` (re-derive the free `D-` number when writing it); verify with `rg -q 'ADR-0050-AMENDED' docs/DEVIATION_LOG.md`.
- `docs/adr/0050-custom-gcode-architecture.md` - one new `## Amendment` section for packet 280 quoting the section-2 exactly sentence verbatim; verify with `rg -q 'packet 280' docs/adr/0050-custom-gcode-architecture.md`.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — `PrintConfigDef` declarations for the four retained keys, exact point/float types, defaults, and minimums.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` — `GCode::apply_print_config` adaptive bounds, probe-count, algorithm, and flavor-floor behavior.
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` — first-layer bounding-box/convex-hull inputs and placeholder publication consumed by machine-start templates.

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Closure record — implementation, drift reconciliation, Rule 8 and gates

Completed 2026-12-29 on `pkt/26-bed-mesh-adaptive-placeholders` (branch base `4a8521061`).

### Summary of implementation

- `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`: declares the four canonical inputs (`PrintConfig.cpp` `PrintConfigDef::init_fff_params`): `bed_mesh_min` `float-list` default `[-99999.0, -99999.0]`, `bed_mesh_max` `float-list` default `[99999.0, 99999.0]`, `bed_mesh_probe_distance` `float-list` default `[50.0, 50.0]` with `min = 0.0`, and `adaptive_bed_mesh_margin` `float` default `0.0` with `min = 0.0`. All three point inputs declare `min_list_length = 2` / `max_list_length = 2`; all four use `unit = "mm"`, `advanced = true`, `group = "Machine G-code"`, and whole-print `denied_scopes`.
- `modules/core-modules/machine-gcode-emit/src/lib.rs`:
  - `parse_bed_mesh_inputs` / `read_bed_mesh_point` validate two-element finite numeric lists (absent keys fall back to the canonical defaults for minimal fixtures; malformed shape/type/margin/probe-minimum reject in `from_config` and at post-pass entry). The manifest resolver enforces element types/bounds; the module enforces the two-element shape the resolver's `float-list` arm leaves to consumers.
  - `compute_adaptive_bed_mesh` collects the XY bounds of every `GCodeCommand::Move` carrying both `x` and `y` (all roles, including custom-G-code moves; non-finite coordinates skipped), expands by `margin`, then clamps `min = max(bed_mesh_min, bbox.min - margin)` / `max = min(bed_mesh_max, bbox.max + margin)` after `GCode::_do_export`'s `cwiseMax`/`cwiseMin` order. An empty/coordinate-less stream uses canonical `BoundingBoxf`'s degenerate `(0, 0)` box (no unresolved tokens).
  - `bed_mesh_probe_count` floors each distance at `1.0` mm and computes `max(3, ceil(size / distance) + 1)`; `bed_mesh_algorithm` selects `"lagrange"` iff `count_x * count_y <= 6`, else `"bicubic"`; Klipper (`gcode_flavor == "klipper"`) raises each axis to at least `4` in the bicubic branch (`GCode::_do_export`). Absent flavor uses Marlin behavior.
  - `format_bed_mesh_scalar` renders bounds with canonical `ConfigOptionFloats` stream-default precision (`%.6g` equivalent: six significant digits, general notation, trimmed zeros).
  - Derived scalars `adaptive_bed_mesh_min_x`, `adaptive_bed_mesh_min_y`, `adaptive_bed_mesh_max_x`, `adaptive_bed_mesh_max_y`, `bed_mesh_probe_count_x`, `bed_mesh_probe_count_y`, and `bed_mesh_algo` are inserted into `base_lookup` (the module site-variable map over which `site_lookup` layers) before the `config.keys()` sweep. The four raw input keys are listed in `BED_MESH_RAW_KEYS` and skipped by that sweep and the vector lookup, so raw inputs never publish as placeholders.
  - `gcode_flavor` resolution was hoisted ahead of the lookup build so the same `FlavorClass` drives the Klipper mesh floor, bed start-sync gate, and RepRapFirmware spellings.
- `modules/core-modules/machine-gcode-emit/tests/bed_mesh_adaptive_tdd.rs`: new suite with 11 tests — manifest declarations/defaults via TOML and assembled registry, `defaults_small_large_bbox`, `empty_stream_emits_origin_degenerate_box_without_unresolved_tokens`, `margin_expands_bounds`, `configured_bounds_clamp`, `probe_distance_floor`, `algorithm_boundary`, `klipper_and_missing_flavor`, `template_substitution_end_to_end`, `malformed_point_type_rejected`, `no_serialize_padding_change`.
- `modules/core-modules/machine-gcode-emit/Cargo.toml`: adds `slicer-config` as a dev-dependency only (for the real manifest-resolution `TypeMismatch` / `OutOfRange` proof); Cargo.lock gains the one matching edge.
- `crates/slicer-runtime/tests/integration/machine_start_end_gcode_emission_tdd.rs`: its manual schema-default seeding now handles `float-list` defaults as numeric `ConfigValue::List` values instead of the string sentinel used for string fields (production resolution already delivered a numeric list; the test fixture was the only leg delivering a debug string).
- Docs: regenerated `docs/15_config_keys_reference.md`; annotated 04 (all four keys Tier B, owner `machine-gcode-emit`) and 05 (P46 = packet 280); appended ADR-0050 `## Amendment — 2026-12-29 (packet 280)` quoting the §2 "exactly" sentence verbatim; added `D-288-ADR-0050-AMENDED` to `docs/DEVIATION_LOG.md`.

### Drift reconciliation (packet vs current master)

1. **Counts (re-derived on the final tree).** `HOST_RUNTIME_KEYS` has **206** rows (no host key added by this packet); `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/compat/orca.rs`) has **16** rows (the file's neighbouring comment saying "29 rows" is stale upstream text; the table is unchanged and `git diff -- crates/slicer-gcode/src/compat/orca.rs crates/slicer-gcode/src/serialize.rs` is empty). `cargo xtask gen-config-docs --check` reports **748 module keys, 224 host keys, 35 Orca deviation(s)** after adding the four module keys (pre-packet 744 module keys); none of the four appears in `ORCA_CONFIG_PADDING`, `ORCA_CONFIG_REJECTED_KEYS`, or `serialize.rs`.
2. **Ledger IDs re-derived at write time.** `docs/DEVIATION_LOG.md` max row IDs were `DEV-258` (next `DEV-259`) and `D-287` (next `D-288`). The packet's authored label `D-280-ADR-0050-AMENDED` used a stale counter (the `D-` series is a separate counter, not the packet number; precedent `D-285-ADR-0051-AMENDED` is packet 187). Minted **`D-288-ADR-0050-AMENDED`**; AC-8's `rg -q 'ADR-0050-AMENDED'` matches the suffix.
3. **`denied_scopes = ["extruder", "tool"]` rule.** Current master's `scope_eligibility_tdd` requires every manifest key that denies `tool` to deny `extruder` too (whole-print policy). All four machine/printer bed-mesh keys author the canonical whole-print set `["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]` (`WHOLE_PRINT_ONLY_SCOPES`), matching sibling `machine-gcode-emit` printer keys such as `curr_bed_type`/`bed_temperature_formula`; the post-pass consumes one global `ConfigView` over the whole command stream and has no narrower-scope consumer, so every sub-print scope is denied.
4. **Canonical `lagrange` branch is unreachable through emitted placeholders.** Canonical `GCode::_do_export` floors each probe count at `3`, so the emitted product is always at least `9` and the `probe_count_x * probe_count_y <= 6` branch can never fire end-to-end. The port implements the canonical formula verbatim (keeps the `<= 6` selector in `bed_mesh_algorithm`) and AC-5 is pinned both directly (`(2,3) -> lagrange`, `(2,4) -> bicubic`) and end-to-end (`3,3 -> bicubic`, `4,4 -> bicubic` with exact integer counts). OrcaSlicer 2.5.1 emits `bicubic` on all differential cases, matching this finding.
5. **Two-element point shape lives at the module boundary.** `slicer-config::resolution::validate_extension` checks `float-list` element types and component bounds but does not enforce `min_list_length`/`max_list_length` or list length; non-list / non-numeric values reject with `ConfigResolutionError::TypeMismatch`, and a negative `bed_mesh_probe_distance` component rejects with `OutOfRange { min: Some(0.0), index: Some(0) }`. `parse_bed_mesh_inputs` rejects one-element, three-element, and scalar point values at `from_config` / post-pass with a `TypeMismatch`-named error, covering the "not a two-element float-list" clause end-to-end.
6. **Runtime test-harness float-list seeding.** `machine_start_end_gcode_emission_tdd` manually seeded schema defaults and treated every non-scalar field type as a string sentinel, handing the guest `bed_mesh_min` as `ConfigValue::String` and failing 19 tests after the manifest gained float-list defaults. Added a `float-list` arm that seeds the comma-joined default as `ConfigValue::List` of `Float` into both pipeline and binding sources (production `resolve_scope_stack`/`seed_registry_defaults` already did this). One pre-existing failure remains in that binary — see Gates.
7. **Workspace / guest lockfiles.** Root `Cargo.lock` gains `slicer-config` in `machine-gcode-emit`'s dev-dependency list only. The mandated `cargo xtask build-guests --sync-locks` updated `modules/core-modules/interlocking-beams/wit-guest/Cargo.lock` (`bitflags 2.13.2 -> 2.13.3`); kept so the freshness/lock gate exits 0.
8. **Stray ignored module directories (environment).** Before the `slicer-config` census tests could run, five pre-existing gitignored wasm-only directories under `modules/core-modules/` (`billow-fuzzy-skin`, `perlin-fuzzy-skin`, `ridged-multi-fuzzy-skin`, `ripple-fuzzy-skin`, `voronoi-fuzzy-skin`) had no same-stem manifest and tripped `registry_census_tdd`'s module-directory discovery (`module directory ... has no same-stem manifest`); they are absent from git and `Cargo.toml`. Moved to `C:\Users\agpen\AppData\Local\Temp\opencode\pkt26-stray-wasm-orphans`; no tracked file changed.

### Rule 8 live differential against installed OrcaSlicer 2.5.1

- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`; generated artifacts carry `; generated by OrcaSlicer 2.5.1 on 2026-12-29`. Presets: `target/orca-vendor/BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, `target/orca-vendor/BBL/process/0.20mm Standard @BBL X1C.json`, `target/orca-vendor/BBL/filament/Bambu PLA Basic @BBL X1C.json` (vendor `BBL.json` version `02.08.00.16`).
- **Models:** `resources/20mm_cube.obj` (20 mm cube) and synthetic `large_120x80.obj` (120 x 80 x 10 mm box) generated by the driver at `C:\Users\agpen\AppData\Local\Temp\opencode\orca-26\models\large_120x80.obj`; driver `C:\Users\agpen\AppData\Local\Temp\opencode\orca-26\run_pkt26.py`, results `results.json`.
- **Orca command shape:** `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments <filament> --logfile <log> --outputdir <dir> --machine-start-gcode ";PKT26 MESH min={adaptive_bed_mesh_min[0]},{adaptive_bed_mesh_min[1]} max={adaptive_bed_mesh_max[0]},{adaptive_bed_mesh_max[1]} count={bed_mesh_probe_count[0]},{bed_mesh_probe_count[1]} algo={bed_mesh_algo}" --skirt-loops=0 --skirt-height=0 --brim-width=0 --enable-prime-tower=0 [per-case overrides] <model>`. `--skirt-height=0` is required for a clean comparison: canonical `Print::_make_skirt`'s `append_skirt_loops_for_hull` adds a `skirt_distance` (2 mm default) hull offset even at `skirt_loops=0` whenever `skirt_height > 0`, inflating Orca's box by 2 mm per side.
- **Port command shape:** `target/debug/pnp_cli.exe slice --model <model> --config <case>/cfg.json --module-dir modules/core-modules --no-default-module-paths --no-progress-events --output <out.gcode>`, configs mirroring the 256 x 256 bed, `nozzle_diameter = 0.4`, skirt/brim/prime-tower off, and the migrated scalar start template `;PKT26 PNP min=[adaptive_bed_mesh_min_x],[adaptive_bed_mesh_min_y] max=[adaptive_bed_mesh_max_x],[adaptive_bed_mesh_max_y] count=[bed_mesh_probe_count_x],[bed_mesh_probe_count_y] algo=[bed_mesh_algo]`.

| Case | Overrides / model | OrcaSlicer 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|---|
| `small-default` | 20 mm cube, defaults | min `118,118` max `138,138`, count `3,3`, `bicubic` | min `118.225,118.225` max `137.775,137.775`, count `3,3`, `bicubic` | Counts/algo match; bounds delta 0.225 mm/side (moves wall-centerline bbox vs contour hull) |
| `large-default` | 120 x 80 box, defaults | min `68,88` max `188,168`, count `4,3`, `bicubic` | min `68.225,88.225` max `187.775,167.775`, count `4,3`, `bicubic` | Counts/algo match; bounds delta 0.225 mm/side |
| `margin-2p5` | 20 mm cube, `adaptive_bed_mesh_margin = 2.5` | min `115.5,115.5` max `140.5,140.5`, count `3,3`, `bicubic` | min `115.725,115.725` max `140.275,140.275`, count `3,3`, `bicubic` | Both expand own bbox by exactly 2.5 mm/side; counts/algo match |
| `probe-floor` | 20 mm cube, `bed_mesh_probe_distance = 0.25,0.5` | count `21,21`, `bicubic` | count `21,21`, `bicubic` | Match: both floor spacing to 1.0 mm; ceil(20/1)+1 = ceil(19.55/1)+1 = 21 |
| `probe-asym` | 20 mm cube, `bed_mesh_probe_distance = 2.0,0.25` | count `11,21`, `bicubic` | count `11,21`, `bicubic` | Match: X 2.0 mm spacing kept (`11`), Y floored (`21`) |
| `clamp-bounds` | 20 mm cube, `bed_mesh_min = 110,120`, `bed_mesh_max = 135,150` | min `118,120` max `135,138`, count `3,3`, `bicubic` | min `118.225,120` max `135,137.775`, count `3,3`, `bicubic` | Match on independent clamps (min_y = 120, max_x = 135 exact; unclamped ends keep bbox delta) |
| `klipper-floor` | 20 mm cube, `gcode_flavor = klipper` | count `4,4`, `bicubic` | count `4,4`, `bicubic` | Match: Klipper raises 3x3 counts to 4 per axis |

Rule 8 observations: every case matches OrcaSlicer 2.5.1 on probe counts, integer axes, algorithm, clamping, margin arithmetic, and Klipper floor (7/7). Unclamped bounds differ by **0.225 mm per side** because the post-pass sees emitted wall-centerline `Move` coordinates (`118.225..137.775` for a centred 20 mm cube) while canonical `Print::finalize_first_layer_convex_hull` hulls the first-layer slice outer contours (`118..138`); this is the packet's recorded moves-bbox-vs-first-layer-hull divergence (narrower by 0.225 mm/side on plain extrusions; custom travel moves outside the footprint widen the port box conservatively, and no MeshIR/SliceIR geometry crosses this post-pass seam). Orca's `lagrange` selector (`product <= 6`) is unreachable in the installed binary too because the canonical minimum-3 floor yields products >= 9; all seven Orca outputs and all port outputs are `bicubic`.

Review artifacts (14 files, verified mesh lines contain resolved numbers with no `[`/`{` tokens): `D:\slicerProject\review_artifacts\gcode\pkt26-{small-default,large-default,margin-2p5,probe-floor,probe-asym,clamp-bounds,klipper-floor}.gcode` and `pkt26-orca-{...}.gcode`.

### Verification gates

All commands ran with `CARGO_INCREMENTAL=0`; test runs tee to `target/test-output.log`. Results on the final tree:

- `cargo xtask build-guests --sync-locks` — exit `0` (65 lockfiles synced, 27 root-workspace members skipped; `interlocking-beams` guest lock `bitflags 2.13.3`).
- `cargo xtask build-guests` / `cargo xtask build-guests --force` — exit `0` (92 guests built); `cargo xtask build-guests --check` — exit `0` (fresh, both before and after the final `--force` in-tree refresh).
- `cargo xtask gen-config-docs` — exit `0` (`748 module keys, 224 host keys, 35 Orca deviation(s)`); `cargo xtask gen-config-docs --check` — exit `0`.
- `cargo test -p machine-gcode-emit --test bed_mesh_adaptive_tdd` — `11 passed; 0 failed` (all AC-1..7, AC-N1, AC-N2 plus manifest and empty-stream cases).
- `cargo test -p machine-gcode-emit` — all 15 test binaries green (bed_mesh 11; machine_gcode_emit_tdd 45; by_object 10; thermal_emission 10; semm 8; bed_temperature 5; prime_tower 4; spiral 3; thermal_schema 3; flush_keys 2; pressure_advance 2; fast_purge 1; manual_filament 1; binding 1; lib/doc 0).
- `cargo test -p slicer-config --test registry_census_tdd --test registry_assembly_tdd --test scope_eligibility_tdd --lib` — `16 + 34 + 10 + 13 passed; 0 failed`.
- `cargo test -p slicer-ir` — all 30 test binaries passed, 0 failed.
- `cargo test -p slicer-gcode --lib` — `47 passed; 0 failed`.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock_tdd` — `18 passed; 0 failed`.
- `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission_tdd` — `22 passed; 1 failed`: the sole failure is `fast_purge_keys_omitted_from_config_block` (F688.641 vs F697.128 and a layer-3 retract difference between default and explicit `prime_volume_mode = Default` slices); reproduced identically at branch HEAD with this packet's working-tree changes stashed, so it is pre-existing and unrelated to the bed-mesh seam.
- `cargo test -p slicer-runtime --test integration -- gcode_header_thumbnail_config_blocks_tdd` — `29 passed; 0 failed`.
- `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd` — `22 passed; 0 failed`.
- `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit_tdd` — refreshed via `build-guests --force`; 1 passed, 0 failed.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit `0` (pre-existing `slicer-wasm-host` wasm warnings only).
- `cargo clippy --workspace --all-targets -- -D warnings` — exit `0`.
- `cargo xtask check-literals` — exit `0` (`0 violation(s) in 0 file(s) (watchlist: 261 types)`).
- `cargo xtask check-test-quality` — exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit `0` (`98 package(s) clean`).
- AC-8 greps (`rg -q 'ADR-0050-AMENDED' docs/DEVIATION_LOG.md && rg -q 'Amendment.*packet 280' docs/adr/0050-custom-gcode-architecture.md`) — PASS; Doc Impact greps for doc 15/04/05 — PASS.
- `git diff --stat -- crates/slicer-gcode/src/serialize.rs crates/slicer-gcode/src/compat/orca.rs` — empty (no padding/serializer change).

### Remaining recorded risks and follow-up notes

- Moves-bbox stands in for canonical first-layer convex hull (0.225 mm/side narrower on plain extrusions; custom moves can widen it and over-probe). A future geometry-carrier packet could replace the bbox source without changing the placeholder seam.
- Canonical vector-index placeholder syntax (`{adaptive_bed_mesh_min[0]}` / `[adaptive_bed_mesh_min[0]]`) is not supported by PnP's single-pass `[snake_case_key]` substitution; templates must use the scalar names (`[adaptive_bed_mesh_min_x]`, etc.), matching the packet's recorded migration obligation.
- `fast_purge_keys_omitted_from_config_block` remains pre-existing red at branch HEAD (reproduced with changes stashed); tracked outside this packet.
- `docs/specs/orca-feature-gap/map.md` and `docs/07_implementation_status.md` were deliberately not edited (the latter was restored to HEAD after a local `check-deviations` run regenerated it). No new numbered issue files were allocated.
