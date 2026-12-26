---
packet: orca-feature-gaps_24_gcode-output-emitter-modes
status: draft
legacy_id: 278-gcode-output-emitter-modes (P44)
backlog_source: docs/specs/orca-feature-gap/issues/51-author-packet-p44-others-g-code-output-emitter.md
reauthored_by: docs/specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md
---

# G-code output modes, object labels, `gcode_skip_config_block`, and internal-travel retract policy

## Goal

Make `exclude_object`, `gcode_comments`, `gcode_label_objects`, `gcode_skip_config_block`, and `reduce_infill_retraction` drive live, canonical-equivalent decisions using the existing host emitter (`crates/slicer-gcode`), host serializer (`ThumbnailAwareSerializer` in `crates/slicer-gcode/src/serialize.rs`), and `com.core.path-optimization-default` (`modules/core-modules/path-optimization-default`). Drop `gcode_flavor`, which is already live. Keep `support_object_skip_flush` with ticket [203](../../specs/orca-feature-gap/issues/203-by-object-m624-skip-flush-mask.md), and return `filename_format` to host-export/CLI.

## Why

Re-authored from the legacy 5-file draft under [216](../../specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md) and [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) row 24, applying Authoring Rules 1–6, 8, and 9 plus the systemic drift fixes:

- **`gcode_flavor` is already live** (`HOST_RUNTIME_KEYS` in `crates/slicer-ir/src/resolved_config.rs`, declared with no module default in `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`, resolved in `crates/slicer-runtime/src/run.rs`, implemented in `GcodeFlavor` in `crates/slicer-gcode/src/flavor.rs`). It is dropped from this packet's scope. Note: `GcodeFlavor::from_config_str` still warns and falls back to `GcodeFlavor::Marlin` on unknown strings rather than rejecting; that strictness gap is routed to a follow-up ticket draft in ticket 216 (Rule 9).
- **No new typed `ResolvedConfig` fields (S8).** The legacy draft proposed adding three typed fields to `ResolvedConfig`, which would perturb the frozen postcard layout of `RegionMapIR`. The host-consumed emitter keys (`exclude_object`, `gcode_comments`, `gcode_label_objects`, `gcode_skip_config_block`) belong in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with extension accessors matching `ResolvedConfig::belt_config` and `ResolvedConfig::resolution`.
- **Registry/padding disjointness (S4).** `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) currently contains `("reduce_infill_retraction", "0")`. The e2e canary in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` fails if any padding row names a registry-declared key. That twin **must be deleted** in the same step that declares `reduce_infill_retraction`. None of the other four retained keys have padding twins (verified against `ORCA_CONFIG_PADDING`).
- **By-object `;OBJECT:<id>` seam (S14).** Packet 58 (`orca-feature-gaps_58_by-object-emission`) emits `;OBJECT:<id>` markers per instance in object-major mode, and `modules/core-modules/machine-gcode-emit/src/lib.rs` splices `printing_by_object_gcode` immediately before each `;OBJECT:` marker after the first. Object labels and firmware exclusion markers must key off that per-instance seam in by-object mode without interfering with `machine-gcode-emit`'s splice site, and off `PrintEntity.region_key.object_id` contiguous runs in by-layer mode.
- **Bounds path (S3) and no module default on host keys (S9).** Validation runs through `assemble_registry` → `resolve_scope_stack` → `validate_extension` (`crates/slicer-config`), not the retired `ConfigBoundsIndex::check` adapter. Any manifest mirror of a host key omits `default` to avoid `RegistryWarning::ModuleDefaultForHostKey`.
- **Folded from [165](../../specs/orca-feature-gap/issues/165-audit-post-snapshot-upstream-additions.md):** `gcode_skip_config_block` (`coBool`, canonical default `false`, `GCode::_do_export` in `GCode.cpp`) is added here. Both `gcode_skip_config_block` and `reduce_infill_retraction` are eligible for direct implementation without waiting for the rest of this packet if scheduled separately.

## Scope

- **In:**
  - `exclude_object` (`HOST_RUNTIME_KEYS`, `bool`, default `false`): flavor-specific firmware object-exclusion commands (`EXCLUDE_OBJECT_DEFINE`/`START`/`END` for Klipper; `M486 S<n>`/`M486 S-1` for Marlin/Marlin2/RepRapFirmware; none for Repetier), keyed by `PrintEntity.region_key.object_id` runs (by-layer) or packet 58's per-instance boundary (by-object).
  - `gcode_label_objects` (`HOST_RUNTIME_KEYS`, `bool`, default `true`): independent `; OBJECT_START id=<safe>` / `; OBJECT_END id=<safe>` comments around object runs/instances, with CR/LF escaped to `_`. Disabling it leaves `exclude_object` firmware markers intact.
  - `gcode_comments` (`HOST_RUNTIME_KEYS`, `bool`, default `false`): opt-in per-entity `; filament: tool=<n> role=<label>` diagnostic before each extrusion entity's first extruding move. Structural preview comments (`;LAYER_CHANGE`, `;Z:`, `;HEIGHT:`, `;TYPE:`) stay unconditional.
  - `gcode_skip_config_block` (`HOST_RUNTIME_KEYS`, `bool`, default `false`, folded from ticket 165; direct-impl eligible): suppress `serialize_config_block` in `ThumbnailAwareSerializer::serialize_gcode` (`crates/slicer-gcode/src/serialize.rs`) when `true`.
  - `reduce_infill_retraction` (`modules/core-modules/path-optimization-default/path-optimization-default.toml`, `bool`, default `false`; direct-impl eligible): opt-in internal-travel retract/unretract/Z-hop suppression inside `PathOptimizationDefault::run_path_optimization`, requiring exact `RegionKey` match, non-perimeter destination, `sparse_infill_density > 0`, and full segment containment inside `PerimeterRegionView::sparse_infill_area()`. **Deletes** `("reduce_infill_retraction", "0")` from `ORCA_CONFIG_PADDING`.
- **Out (with Rule 9 carriers):**
  - `gcode_flavor`: **dropped (already live)**; strict unknown-value rejection follow-up drafted in ticket 216 (re-derived: `GcodeFlavor::from_config_str` falls back to `Marlin` with `log::warn!`).
  - `support_object_skip_flush`: stays with ticket [203](../../specs/orca-feature-gap/issues/203-by-object-m624-skip-flush-mask.md) (Bambu `M624` skip-flush mask). Zero behavioral occurrences outside `serialize.rs`.
  - `filename_format`: returned to queue as host-export/CLI (`Cmd::Slice` in `crates/pnp-cli/src/main.rs` owns `--output` / stdout; `DefaultGCodeEmitter` never touches filesystem paths). Follow-up ticket drafted in ticket 216.
  - Per-instance copy exclusion identity when a single model has multiple physical copies in by-layer mode (`LayerCollectionIR` carries `RegionKey.object_id`, not a separate copy index; follow-up drafted in ticket 216).
  - Klipper `EXCLUDE_OBJECT_DEFINE` `CENTER=` / `POLYGON=` metadata (requires object footprint geometry not carried in `LayerCollectionIR`; follow-up drafted in ticket 216).

## Depends on

None blocking. Coordinates with packet `orca-feature-gaps_58_by-object-emission` (`;OBJECT:<id>` seam, already implemented).

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM (`path-optimization-default`): run `cargo xtask build-guests --check` after manifest/guest edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

### Key disposition table (Authoring Rules 1–6)

Zero declaration-only keys. Every key drives a behaviour-changing decision point at a non-default value.

| Key | Owner / carrier | Canonical type / default | Canonical consumer (`OrcaSlicerDocumented`) | Padding twin to delete |
| --- | --- | --- | --- | --- |
| `exclude_object` | `HOST_RUNTIME_KEYS` → `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::set_object_info`, `GCode::process_layer`, `GCode::_do_export` (`GCode.cpp`) | none |
| `gcode_label_objects` | `HOST_RUNTIME_KEYS` → `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) | `coBool`, `true` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::process_layer` (`GCode.cpp`); `GCodeWriter` object start/end writers (`GCodeWriter.cpp`) | none |
| `gcode_comments` | `HOST_RUNTIME_KEYS` → `DefaultGCodeEmitter` (`crates/slicer-gcode/src/emit.rs`) | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::_extrude` (`GCode.cpp`); `GCodeWriter::full_gcode_comment` (`GCodeWriter.cpp`) | none |
| `gcode_skip_config_block` | `HOST_RUNTIME_KEYS` → `ThumbnailAwareSerializer` (`crates/slicer-gcode/src/serialize.rs`) | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::_do_export` (`GCode.cpp`) | none |
| `reduce_infill_retraction` | `modules/core-modules/path-optimization-default` (`path-optimization-default.toml`) | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::needs_retraction` (`GCode.cpp`) | **delete** `("reduce_infill_retraction", "0")` in `crates/slicer-gcode/src/serialize.rs` |
| `gcode_flavor` | *dropped (already live)* | `coEnum`, `marlin` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) | none |
| `support_object_skip_flush` | *deferred → ticket 203* | `coBool`, `false` | `GCode::process_layer` (`GCode.cpp`) | untouched (ticket 203) |
| `filename_format` | *returned → host-export ticket draft* | `coString` | `Print::output_filename` (`Print.cpp`), `PrintBase::output_filename` (`PrintBase.cpp`) | none |

### Object runs, exclusion markers, and `;OBJECT:<id>` seam

- **By-layer mode:** while `DefaultGCodeEmitter::emit_instance` walks `LayerCollectionIR.ordered_entities`, track the active `PrintEntity.region_key.object_id`. On transition, close the previous run and open the next; close the final run at layer end. Empty layers emit no run. Object runs never cross layer boundaries.
- **By-object mode (packet 58 seam):** `DefaultGCodeEmitter::emit_gcode_for` already brackets each instance with `;OBJECT:<id>`. Emit any enabled `gcode_label_objects` / `exclude_object` start marker immediately **after** `;OBJECT:<id>` (never ahead of it, so `machine-gcode-emit`'s `printing_by_object_gcode` splice immediately before `;OBJECT:<id>` remains untouched), and close the marker at the end of that instance.
- **Safe encoding:**
  - Firmware object token: `pnp_` + lowercase UTF-8 hex of the raw ID (total, collision-free, injection-safe).
  - `M486` ordinals: 0-based indices assigned by lexicographically sorted unique raw IDs (deterministic, no hash iteration order).
  - Human comment ID: replace `\r` and `\n` with `_` so no ID can inject a G-code line.
- **Flavor matrix** (matching `GCode::set_object_info` / `GCode::process_layer` in `GCode.cpp`):
  - `GcodeFlavor::Klipper`: leading sorted `EXCLUDE_OBJECT_DEFINE NAME=pnp_<hex>`, run/instance `EXCLUDE_OBJECT_START NAME=pnp_<hex>` / `EXCLUDE_OBJECT_END NAME=pnp_<hex>`.
  - `GcodeFlavor::Marlin`, `Marlin2`, `RepRapFirmware`: run/instance `M486 S<ordinal>` / `M486 S-1` (plus optional leading `M486 S<ordinal>` / `M486 A<name>` / `M486 S-1` definition block matching `GCode::set_object_info` — verify exact Klipper/Marlin parity in the Rule 8 differential).
  - `GcodeFlavor::Repetier`: no exclusion commands emitted.
- **Labels and markers are independent:** `gcode_label_objects = false` removes `; OBJECT_START` / `; OBJECT_END` without suppressing `exclude_object` firmware commands, and vice versa.

### Verbose extrusion diagnostics (`gcode_comments`)

- Emit `; filament: tool=<current_tool> role=<label>` (with `;TYPE:` stripped from `orca_type_label`) immediately before each extrusion entity's first move with nonzero `E`.
- Never emit for travel-only or zero-extrusion entities.
- Structural preview comments (`;LAYER_CHANGE`, `;Z:`, `;HEIGHT:`, `;TYPE:`) remain unconditional when `gcode_comments = false`.

### Config-block skip (`gcode_skip_config_block`)

- `ThumbnailAwareSerializer::serialize_gcode` (`crates/slicer-gcode/src/serialize.rs`) checks `gcode_skip_config_block` resolved from `self.raw_config` (using `slicer_ir::resolved_config::extract_bool`, defaulting to `false`, matching `DEFAULT_GCODE_ADD_LINE_NUMBER` in `crates/slicer-runtime/src/run.rs`).
- When `true`, omit the entire `serialize_config_block` output (`; CONFIG_BLOCK_START` through `; CONFIG_BLOCK_END`), matching `GCode::_do_export`'s `if (!skip_config_block)` guard (`GCode.cpp`).
- When `false` (default), output is byte-identical.

### Internal-travel retract policy (`reduce_infill_retraction`)

- Canonical `GCode::needs_retraction` (`GCode.cpp`) skips retraction (and paired unretract/Z-hop) iff:
  `!is_perimeter(role) && m_config.reduce_infill_retraction && m_layer != nullptr && m_config.sparse_infill_density.value > 0 && travel_inside_internal_regions(...)`.
- In `PathOptimizationDefault::run_path_optimization` (`modules/core-modules/path-optimization-default/src/lib.rs`), evaluate each consecutive ordered-entity transition (`end_point` → `start_point`) against the destination region's `PerimeterRegionView::sparse_infill_area()` (`crates/slicer-sdk/src/views.rs`).
- Containment check (`travel_segment_inside_expolygon`, private helper converting ring points via `Point2::to_mm`): both endpoints inside the contour and outside all holes, and the segment does not intersect any contour or hole boundary edge (`slicer_ir::point_in_polygon_winding` plus deterministic segment-edge intersection).
- Suppression requires ALL of: `reduce_infill_retraction == true`, exact matching `RegionKey`, destination role not a perimeter (`OuterWall` / `InnerWall` / `ThinWall`), `sparse_infill_density > 0.0`, and full segment containment. Any missing premise emits the configured `Retract` / `ZHop` / travel `Move` / `Unretract`.
- **Note on default change:** existing `path-optimization-default` tests treat same-region wall loops as implicitly suppressed. Restoring canonical `reduce_infill_retraction = false` retracts on default profiles where canonical does; update stale baseline expectations to canonical-correct output (AGENTS.md §Test Discipline).

### Recorded divergences

- **Host-runtime extensions instead of typed `ResolvedConfig` fields:** keeps `RegionMapIR` postcard layout stable.
- **No `CENTER=`/`POLYGON=` on Klipper `EXCLUDE_OBJECT_DEFINE` and object-ID rather than copy-index granularity:** `LayerCollectionIR` carries `RegionKey.object_id`, not per-instance polygons or copy IDs (follow-up drafts in ticket 216).
- **Per-entity verbose comment:** emits one `; filament:` line per extrusion entity rather than per-segment free-text explanations (matches `GCodeWriter::full_gcode_comment` signal without multi-megabyte SD-card bloat).

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cite by file + function only):

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declarations and defaults for `gcode_flavor` (`coEnum`, `marlin`), `gcode_skip_config_block` (`coBool`, `false`), `gcode_label_objects` (`coBool`, `true`), `exclude_object` (`coBool`, `false`), `gcode_comments` (`coBool`, `false`), `reduce_infill_retraction` (`coBool`, `false`), `filename_format` (`coString`).
- `src/libslic3r/GCode.cpp` `GCode::_do_export`: `skip_config_block` guard around `; CONFIG_BLOCK_START ... ; CONFIG_BLOCK_END`, `m_enable_exclude_object` call to `set_object_info`.
- `src/libslic3r/GCode.cpp` `GCode::set_object_info`: `EXCLUDE_OBJECT_DEFINE` / `M486` definitions.
- `src/libslic3r/GCode.cpp` `GCode::process_layer`: independent `gcode_label_objects` vs `m_enable_exclude_object` run start/end emission.
- `src/libslic3r/GCode.cpp` `GCode::_extrude`: `m_config.gcode_comments` verbose diagnostic gate.
- `src/libslic3r/GCode.cpp` `GCode::needs_retraction`: `!is_perimeter(role) && reduce_infill_retraction && sparse_infill_density > 0 && travel_inside_internal_regions`.
- `src/libslic3r/GCodeWriter.cpp`: `m_gcode_label_objects_start` / `m_gcode_label_objects_end` emission.
- `src/libslic3r/Print.cpp` `Print::output_filename` / `src/libslic3r/PrintBase.cpp` `PrintBase::output_filename`: `filename_format` belongs to export path naming.

## Acceptance criteria

Every test follows `docs/22_test_quality.md`: independent oracle derived from canonical formulas, nonempty population assertions before every loop, negative controls, loud failure on missing fixtures.

- **AC-1** Klipper object runs (`exclude_object = true`, `gcode_flavor = "klipper"`): given a layer with runs `part-a`, `part-b`, `part-a`, `DefaultGCodeEmitter::emit_gcode` emits one leading `EXCLUDE_OBJECT_DEFINE NAME=pnp_706172742d61` and one `...706172742d62` (sorted), and brackets the three runs with `EXCLUDE_OBJECT_START` / `EXCLUDE_OBJECT_END` in run order. At default `exclude_object = false`, zero `EXCLUDE_OBJECT_*` or `M486` lines appear. `cargo test -p slicer-gcode --test gcode_output_modes_tdd -- exclude_object_klipper_runs`
- **AC-2** Firmware marker matrix (`exclude_object = true`): `marlin`, `marlin2`, and `reprapfirmware` assign 0-based ordinals by sorted raw object ID and bracket each run with `M486 S<ordinal>` / `M486 S-1`; `repetier` emits zero `M486` or `EXCLUDE_OBJECT_` lines. `cargo test -p slicer-gcode --test gcode_output_modes_tdd -- exclude_object_firmware_matrix`
- **AC-3** Human labels and injection guard: at default `gcode_label_objects = true`, every run is bracketed by `; OBJECT_START id=...` / `; OBJECT_END id=...`. At `gcode_label_objects = false`, those comments disappear while `exclude_object` firmware markers remain intact. An ID containing `\r\n` is escaped to `_` in comments and hex-encoded in firmware tokens, never creating a new G-code line. `cargo test -p slicer-gcode --test gcode_output_modes_tdd -- human_object_labels_and_injection_guard`
- **AC-4** By-object `;OBJECT:<id>` seam compatibility: in a two-instance by-object emission (`emit_gcode_for` with `PrintSequence::ByObject`) with `exclude_object = true` and `gcode_label_objects = true`, each instance's `;OBJECT:<id>` marker precedes its start label/marker so `machine-gcode-emit`'s splice site immediately before `;OBJECT:<id>` stays intact. `cargo test -p slicer-gcode --test by_object_emission_tdd -- object_markers_follow_by_object_sentinel`
- **AC-5** Verbose diagnostics: with `gcode_comments = true`, a two-segment sparse-infill entity gets exactly one `; filament: tool=0 role=Sparse infill` line before its first extruding move, and travel-only / zero-E entities get none. With `gcode_comments = false`, that line is absent while `;LAYER_CHANGE`, `;Z:`, `;HEIGHT:`, and `;TYPE:Sparse infill` are unchanged. `cargo test -p slicer-gcode --test gcode_output_modes_tdd -- verbose_extrusion_comments_gate`
- **AC-6** `gcode_skip_config_block`: with `gcode_skip_config_block = true`, `ThumbnailAwareSerializer::serialize_gcode` emits zero `; CONFIG_BLOCK_START` and zero `; CONFIG_BLOCK_END` lines while the executable body and header are preserved. With `gcode_skip_config_block = false` (default), the config block is emitted and byte-identical. `cargo test -p slicer-gcode --test gcode_output_modes_tdd -- skip_config_block_gate`
- **AC-7** `reduce_infill_retraction` (non-default `true`, default `false`): for consecutive same-region non-perimeter entities with `sparse_infill_density > 0` and a travel segment fully contained in `sparse_infill_area`, `true` suppresses `Retract`, `Unretract`, and `ZHop`, while `false` emits the full retract/Z-hop/unretract sequence. Negative controls: perimeter destination, `sparse_infill_density == 0`, empty `sparse_infill_area`, segment crossing a contour/hole edge, and differing `RegionKey` all emit retracts in **both** modes. `cargo test -p path-optimization-default --test travel_policy_tdd -- reduce_infill_retraction`
- **AC-8** Padding/registry disjointness: `("reduce_infill_retraction", "0")` is removed from `ORCA_CONFIG_PADDING`, and the e2e canary passes (`slice_end_to_end_tdd`). `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd`
- **AC-N1** Strict type validation: via `assemble_registry` → `resolve_scope_stack` → `validate_extension` (`crates/slicer-config`), non-bool spellings (`exclude_object = "true"`, `gcode_comments = "yes"`, `gcode_skip_config_block = "yes"`, `reduce_infill_retraction = "yes"`) are rejected with a typed validation error. `cargo test -p slicer-config --test resolved_config_view_tdd -- gcode_output_modes_reject_invalid_bools`
- **AC-N2** `support_object_skip_flush` remains unimplemented and undeclared (belongs to ticket 203); `filename_format` remains unimplemented and undeclared (host-export/CLI). Verified via registry inspection (neither key resolves as declared in `assemble_registry`).

## Verification

Run each `cargo test` with `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero pass count via `rg 'test result: ok\. [1-9]' target/test-output.log` (never `| grep -E '^test result'` or `| tail -5`).

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0`; rebuild with `cargo xtask build-guests` after `path-optimization-default` edits)
- `cargo test -p slicer-gcode --test gcode_output_modes_tdd --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p path-optimization-default --test travel_policy_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test resolved_config_view_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- gcode_flavor_config_block 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`

### Rule 8 live differential closure plan (at `/swarm` closure)

Compare `pnp_cli slice` against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Synthetic models: two-object plate (`cube_a`, `cube_b`) and a single cube with sparse infill.

| Case | CLI overrides | Expected comparison |
| --- | --- | --- |
| `exclude_object` Klipper | `--gcode_flavor klipper --exclude_object=1` | `EXCLUDE_OBJECT_DEFINE`/`START`/`END` present around each object run; zero `M486` |
| `exclude_object` Marlin | `--gcode_flavor marlin --exclude_object=1` | `M486 S0`/`S1`/`S-1` present; zero `EXCLUDE_OBJECT_*` |
| `gcode_label_objects` off | `--gcode_label_objects=0 --exclude_object=1` | Object comment labels absent; firmware markers remain |
| `gcode_comments` on | `--gcode_comments=1` | Diagnostic comments added; structural `;TYPE:` comments preserved |
| `gcode_skip_config_block` on | `--gcode_skip_config_block=1` | Zero `; CONFIG_BLOCK_START` / `; CONFIG_BLOCK_END` lines |
| `reduce_infill_retraction` on vs off | `--reduce_infill_retraction=1` vs `=0` (infill density 20% and 0%) | Retract count strictly lower at `=1` with 20% infill; identical at 0% infill |

Paste the command, binary version, and per-case port-vs-Orca table into the closure record. If installed binary and `OrcaSlicerDocumented` disagree, record both and file a ticket (Rule 8).

## Docs impact

- `docs/config/host-keys.toml` `[host_runtime]`: add `exclude_object`, `gcode_comments`, `gcode_label_objects`, `gcode_skip_config_block` (pointing to their `HOST_RUNTIME_KEYS` owner).
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`: annotate `gcode_flavor` dropped (live), `reduce_infill_retraction` owner `path-optimization-default`, `gcode_skip_config_block` added (folded from 165), `filename_format` returned to host-export, `support_object_skip_flush` with ticket 203.

## Open questions

None blocking. Follow-up ticket drafts (strict `gcode_flavor` validation, `filename_format` host-export, copy-index exclusion identity, Klipper `CENTER=`/`POLYGON=` metadata) are carried in the ticket 216 Answer.
