---
status: implemented
packet: orca-feature-gaps_46_top-bottom-shell-thickness
legacy_id: 300-top-bottom-shell-thickness (P74)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/81-author-packet-p74-strength-top-bottom-shells-object-level-planning.md (wayfinder map: Close the OrcaSlicer FFF feature gap)
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 81 (P74).
---

# Packet Contract: orca-feature-gaps_46_top-bottom-shell-thickness

## Goal

Make the 2 P74 shell-thickness keys drive the tree pipeline at canonical value semantics — the solid-layer count floor grows until the printed shell reaches the configured mm thickness — with zero declaration-only keys and byte-identical defaults.

## Scope Boundaries

P74 is two Tier B keys owned by object-level planning (`PrintObject.cpp` in canonical: the `discover_horizontal_shells` top/bottom projection loops), both live in canonical's slicing pipeline and zero-occurrence as behaviour in this tree. Claim-time grounding (ticket 81) holds both in: no live decision point exists (the tree's `resolve_shell_counts` reads only the layer-count keys), no draft packet owns the decision (packet 299's P73 stages own vertical shells, extra-solid insertion, and sparse combination — not the thickness-vs-count floor), and the tier-table owner is accurate but narrowed for this tree — the seam is the host prepass `commit_shell_classification_builtin`, never a module. The packet wires both through two new `ResolvedConfig` fields (per-object via the existing overlay, explicitly not ticket 125's tool axis): the thickness pair extends the count pair's projection walks with the canonical `||` thickness arm. Rule 4 does not fire: the arms branch inside one prepass seam, not cross-module algorithm selection — there are no claim holders to create, mirroring the `seam_position` precedent in the map Notes.

## Prerequisites and Blockers

- Depends on: nothing. All symbols below are live on HEAD (verified at authoring); `commit_shell_classification_builtin`, `resolve_shell_counts`, `compute_region_updates`, `convert_small_sparse_islands`, the `declare_resolved_config!` macro, and `region_map.config_for` are landed tree code, not packet dependencies. Exact canonical formulas the wiring mirrors are borrowed via implementer-side delegated oracle reads (design.md lists them).
- Related work, not a blocker: draft packet 299 (P73 — the same prepass seam gains three stages there; this packet's two arms ride the same `resolve_shell_counts` entry and must merge with — not duplicate — its call signature; sequencing is file-merge order, not an activation dep); ticket 122 (prime-tower body — no shared helper, no dep); ticket 124 (sequential-printing validator — the `Print.cpp` reslice-invalidation entries ride it, named non-borrow); ticket 125 (per-tool model — explicitly NOT this packet's axis: both keys are canonical scalars, carried by the existing per-object overlay, 290/291/296 precedent); ticket 132 (CONFIG_BLOCK reader contract — canonical spellings ride there; no padding edits here, rule 2); packet 264 (top-bottom surfaces — no shared helper, no dep).
- Unblocks: wayfinder ticket 81 (P74 closes when this packet is authored). No edge to any other draft packet (no draft packet mentions either key; the `shell_thickness` substring hits in 299 are the P73 `ensure_vertical_shell_thickness` mode key — a different decision, not ownership).
- Activation blockers: none. One deviation ID is minted (DEV-191, verified absent from the log and all drafts at authoring); if implementation surfaces another, re-derive `max(DEV-*)` over `docs/DEVIATION_LOG.md` + `docs/spec_packets/*/` before writing the row.

## Acceptance Criteria

- **AC-1. Given** `crates/slicer-ir/src/resolved_config.rs`, **when** the host-key declaration is inspected (reconciled from the draft's `declare_resolved_config!` rows to `HOST_RUNTIME_KEYS` + `ResolvedConfig::extensions` accessors, preserving the frozen `RegionMapIR` 4.0.0 Postcard layout), **then** it declares `top_shell_thickness` (float, default `0.6`) and `bottom_shell_thickness` (float, default `0.0`) as `HOST_RUNTIME_KEYS` rows with `denied_scopes = ["extruder", "tool"]` and matching typed accessors. | `rg -q 'key: "top_shell_thickness"' crates/slicer-ir/src/resolved_config.rs && rg -q 'key: "bottom_shell_thickness"' crates/slicer-ir/src/resolved_config.rs 2>&1 | tee target/test-output.log | tail -3`
- **AC-2. Given** a 6-layer uniform 0.2 mm box fixture with `top_shell_layers = 1` and `bottom_shell_layers = 1`, sliced with `top_shell_thickness = 0.6` / `bottom_shell_thickness = 0.6` versus both `0.0` (all else default), **when** their committed `SliceIR` vectors are compared, **then** the `0.6` run stamps strictly more layers with `top_shell_index` / `bottom_shell_index` than the `0.0` run (the projection keeps walking past the count floor until the mm thickness is reached), and the `0.0` run matches the pre-packet baseline (thickness-disabled identity). | `cargo test -p slicer-runtime --lib shell_thickness_extends_projection_past_count 2>&1 | tee target/test-output.log | tail -5`
- **AC-3. Given** a 6-layer uniform 0.2 mm box fixture sliced with defaults unset and default layer counts (`top_shell_layers = 3`, `bottom_shell_layers = 3`, all else default), **when** the committed `SliceIR` is compared to the pre-packet baseline, **then** it is byte-identical (defaults are identity: 3 count-layers at 0.2 mm already cover exactly 0.6 mm, so the top arm's `EPSILON` margin admits no fourth layer; bottom `0.0` is disabled). | `cargo test -p slicer-runtime --lib shell_thickness_defaults_are_identity 2>&1 | tee target/test-output.log | tail -5`
- **AC-4. Given** the packet's disposition table and the deviation log, **when** they are read, **then** the table lists exactly the 2 P74 keys, all wired, with zero declaration-only keys, `DEV-249` (reconciled from the draft's `DEV-191`, which was already taken by a closed row) names this packet's divergences in `docs/DEVIATION_LOG.md`, the regenerated `docs/15` tables contain the new keys, and the doc-15 freshness gate passes. | `rg -q 'declaration-only keys: 0' docs/spec_packets/orca-feature-gaps_46_top-bottom-shell-thickness/requirements.md && rg -q 'DEV-249' docs/DEVIATION_LOG.md && rg -q 'top_shell_thickness' docs/15_config_keys_reference.md && cargo xtask gen-config-docs --check 2>&1 | tee target/test-output.log | tail -5`

## Negative Test Cases

- **AC-N1. Given** a sloping fixture with locked infill paths (ADR-0062/0063 order locks on the sparse domain), **when** `top_shell_thickness = 2.0` engages the extended projection, **then** the locked paths are byte-identical to the locks-off-shape run's locked subset (thickness growth neither clips nor merges locked footprints — the producer self-clipping obligation stays with the lock emitter). | `cargo test -p slicer-runtime --lib shell_thickness_bypasses_locked_paths 2>&1 | tee target/test-output.log | tail -5`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-runtime --lib shell_classification 2>&1 | tee target/test-output.log | tail -5`

## Authoritative Docs

- `docs/01_system_architecture.md` - delegated SUMMARY (prepass vs module seam placement; rule-4 trigger test does not fire).
- `docs/08_coordinate_system.md` - direct range read (mm↔unit boundary helpers for the thickness-vs-print_z comparison).
- `docs/DEVIATION_LOG.md` - direct read of DEV-168/169/171 scalar-vs-vector precedents + ID-convention sample.
- `docs/03_wit_and_manifest.md` - delegated SUMMARY (manifest stanza shape; `ConfigView::from_declared` whitelist does not apply to host-prepass keys).

## Doc Impact Statement (Required)

- `docs/DEVIATION_LOG.md` section "DEV-191" - `rg -q 'DEV-191' docs/DEVIATION_LOG.md`.
- `docs/15_config_keys_reference.md` generated tables gain the 2 keys - `rg -q 'top_shell_thickness' docs/15_config_keys_reference.md`.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` — `discover_horizontal_shells` top/bottom projection loops (the count-floor `i < itop` / `i > ibottom` arms plus the `||` thickness arms against `print_z` / `bottom_z` with the `EPSILON` margin, and the two `combine_holes` follow-ups under the `one_more_layer_below_top_bottom_surfaces = false` flag).
- `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` — `discover_vertical_shells` first/last-layer top/bottom projection loops (the `i < itop || print_z-distance < top_shell_thickness` and `i > ibottom || bottom_z-distance < bottom_shell_thickness` arms).
- `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` — `PrintObject::infill` scatter loops (the `int(i) - n < num_solid_layers || print_z-distance < top_shell_thickness` top arm and the `n - int(i) < num_solid_layers || bottom_z-distance < bottom_shell_thickness` bottom arm).
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — canonical defaults/shapes for both keys (coFloat, top `0.6`, bottom `0.0`, min 0).

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Closure record

**Status.** Implemented on `pkt/46-top-bottom-shell-thickness` (worktree
`D:\slicerProject\pinch_n_print_cli_6`). Both P74 keys are live at canonical
value semantics, declaration-only keys 0, defaults byte-identical on the
6-layer 0.2 mm box, and the workspace gates are green.

### What changed

- **Config carrier (reconciled from the draft).** `top_shell_thickness`
  (float, default `0.6`, min `0`) and `bottom_shell_thickness` (float, default
  `0.0`, min `0`) are `HOST_RUNTIME_KEYS` rows in
  `crates/slicer-ir/src/resolved_config.rs` backed by
  `ResolvedConfig::extensions` (accessors `ResolvedConfig::top_shell_thickness`
  / `bottom_shell_thickness`), with `denied_scopes = ["extruder", "tool"]`,
  `SCOPE_PRINT`, `HostKeyMeta { group: "Strength", unit: "mm", min: 0.0 }`,
  `VectorScope::None`, and no `omit_from_config_block`. `HOST_RUNTIME_KEYS`
  grows 202 -> 204; `docs/config/host-keys.toml` and regenerated
  `docs/15_config_keys_reference.md` carry both rows; `registry_census_tdd`,
  `scope_eligibility_tdd`, `slicer-config` lib and `host_keys_doc_lock_tdd`
  pin them.
- **Prepass wires both thickness arms.**
  `resolve_shell_counts` resolves `ShellCounts { k_top, k_bot,
  top_thickness_mm, bottom_thickness_mm, layer_height_mm }` from the first
  timeline entry's `config_for` and threads it into
  `compute_region_updates_for_mode` and `apply_vertical_shell_projection`.
  - **Horizontal Pass-2 walks** (`compute_region_updates_for_mode`):
    `top_shell_walk_depth` / `bottom_shell_walk_depth` implement canonical
    `discover_horizontal_shells`' count-OR-thickness loop condition: visit
    depth `d` while `d < k` OR `seed.print_z - neighbour.print_z <
    top_thickness - EPSILON` (top) / `neighbour.bottom_z - seed.bottom_z <
    bottom_thickness - EPSILON` (bottom), with `EPSILON = 1e-4` mm,
    `bottom_z = print_z - layer_height`, strict `<`, and `k == 0` disabling the
    whole arm. The guards changed from `k > 1` to `k > 0` so count-1 with a
    non-zero thickness still walks.
  - **Vertical projection** (`apply_vertical_shell_projection`): the
    canonical `discover_vertical_shells` first/last-layer arms (`i < itop ||
    m_layers[i].print_z - print_z < top_shell_thickness - EPSILON` top; `i >
    ibottom || bottom_z - m_layers[i].bottom_z() < bottom_shell_thickness -
    EPSILON` bottom) are wired so the default `ensure_all` mode honours both
    keys too.
- **Visual-Debugger-driven geometry fix.** `project_shadow` no longer applies
  a blanket `offset(-line_width)` per layer. Canonical
  `discover_horizontal_shells` keeps its `solid` seed unchanged across the
  scatter walk (`solid = new_internal_solid` is commented out upstream; only
  the thin-wall trim writes back), and the per-layer shrink made
  thickness-extended shells at depth 3+ visibly smaller than OrcaSlicer 2.5.1.
  The stale `ShellClassificationParams::shell_width_mm` field and its test
  assertions were removed; `opening_radius_mm` is unchanged.
- **Tests.** Three packet tests in `slice_postprocess_prepass.rs`:
  `shell_thickness_extends_projection_past_count` (AC-2; top/bottom extended
  independently, zero-count disable, plus vertical-projection growth on a
  wedge), `shell_thickness_defaults_are_identity` (AC-3; both modes,
  byte-identical default vs explicit zero), `shell_thickness_bypasses_locked_paths`
  (AC-N1; locked carriers unchanged across thickness-on/off). Stale
  pre-P74 fixtures updated to pin the newly-live canonical defaults/mode:
  `extra_solid_pattern_inserts_solid_layers`,
  `shell_classification_extra_solid_runs_before_evst_all_skip`,
  `combination_config`, `vertical_shell_mode_drives_solid_fill` (gentle 45°
  slope fixture; canonical OrcaSlicer 2.5.1 measures `ensure_all` ≈ `none` on
  a steep 1 mm/layer step, so the distinguishing observable is the projected
  geometry), and the two Pass-2 depth-stamp fixtures in
  `crates/slicer-runtime/tests/executor/prepass_slice_and_shell_tdd.rs`
  (`make_region_map` pins `ensure_vertical_shell_thickness = "none"` and both
  thickness floors 0).
- **Docs / ledger.** `docs/DEVIATION_LOG.md` gets `DEV-249`; `requirements.md`
  carries the disposition table ("declaration-only keys: 0"); existing
  `04-asset-tier-assignment.md` / `05-asset-packet-list.md` P74 rows annotated
  (no new issue files, map/07 untouched). `docs/15_config_keys_reference.md`
  regenerated via `cargo xtask gen-config-docs` (725 module keys, 222 host
  keys, 35 Orca deviations).

### Drift reconciliations (recorded per instructions)

1. **`declare_resolved_config!` typed rows -> `HOST_RUNTIME_KEYS` + extensions
   accessors.** Current master freezes `RegionMapIR` at schema `4.0.0`
   (`resolved_config.rs` comments and `region_map_versioned_decode_tdd.rs`);
   recent packets (30, 31, 37, 45, ...) all carry new host keys via
   `ResolvedConfig::extensions`. The draft's two `cli` rows would have changed
   the positional Postcard layout and forced a schema bump that `design.md`
   explicitly excludes. AC-1 in `packet.spec.md` / `requirements.md` now greps
   the two `key: "..."` row declarations; accessors and the registry lock
   tests pin defaults/type/bounds/scope.
2. **`ensure_vertical_shell_thickness` default `ensure_all` (packet 45).**
   Packet 45 landed before this packet and defaults `ensure_all`, which bypasses
   horizontal Pass-2 scatter and runs `apply_vertical_shell_projection`.
   Thickness arms are therefore implemented on both paths, and AC-2's
   `top_shell_index` / `bottom_shell_index` stamp test sets
   `ensure_vertical_shell_thickness = "none"` (the only mode that stamps those
   indices) while also asserting vertical-projection growth under `ensure_all`.
   AC-3 tests byte-identical default identity in both modes.
3. **`DEV-191` collision -> `DEV-249`.** `DEV-191` is already occupied in
   `docs/DEVIATION_LOG.md` by a closed `topological_walk` row. `max(DEV-*)`
   re-derived at write time was `DEV-248`; the new row is `DEV-249`. AC-4 and
   the requirements verification matrix were updated accordingly.
4. **`denied_scopes = ["extruder", "tool"]`.** Both keys are canonical
   object/region-level scalars (explicitly not ticket 125's tool axis), so
   ADR-0075's denial rule requires both `extruder` and `tool` denied while
   keeping object/layer_range/modifier/paint_semantic statable; both were added
   to the `AC1_EXTRUDER_AND_TOOL_DENIED` / `EXTRUDER_AND_TOOL_DENIED_HOST_KEYS`
   rosters.
5. **Bounds policy.** `HostKeyMeta::min = Some(0.0)` is declared from canonical
   `PrintConfig.cpp`; current master's `validate_extension` enforces host
   numeric bounds at resolution (`OutOfRange` naming the key), superseding the
   draft's "negative saturates, never rejects" note. The accessors still
   saturate negative direct-fixture values to `0.0` (disabled).
6. **`ORCA_CONFIG_PADDING` twins.** Both keys previously had padding twins
   (`("top_shell_thickness", "0.6")`, `("bottom_shell_thickness", "0")`).
   Registering them makes those rows shadow registry keys and violates the
   `slice_end_to_end_tdd` padding-disjointness canary, so both twins were
   deleted from `crates/slicer-gcode/src/compat/orca.rs` and replaced by two
   dormant canonical loadable rows (`print_settings_id`,
   `filament_settings_id`) keeping the table at 17 rows so
   `padding_break_counts_accepted_pairs_not_emitted_lines` (96 accepted pairs)
   stays green without editing `serialize.rs` (packet 06 D-06-2 precedent).
7. **No IR/WIT/schema or version churn.** `CURRENT_SLICE_IR_SCHEMA_VERSION`
   4.13.0, `CURRENT_INFILL_IR_SCHEMA_VERSION` 1.3.0,
   `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` 4.0.0, and WIT
   `slicer:ir-handles@2.0.0` are unchanged; no `.wit` file was edited.
8. **`PrintObject::infill` scatter.** Current `OrcaSlicerDocumented`
   `PrintObject::infill` only parallelises `Layer::make_fills` and has no
   thickness scatter loops; the `DEV-249(a)` non-borrow stands and the prepass
   projection already carries thickness into `top_solid_fill` /
   `bottom_solid_fill`.

### Rule 8 live differential

- **Oracle binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code
  header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; port
  `target/debug/pnp_cli.exe`.
- **Presets:** `target/orca-vendor` BBL X1 Carbon 0.4 nozzle + `0.20mm
  Standard @BBL X1C` + Bambu PLA Basic (`--arrange 0`). Installed 2.5.1's
  preset inherits `top_shell_thickness = 1`; for the port-default cases
  (H3/H5) Orca was passed `--top-shell-thickness 0.6 --bottom-shell-thickness
  0` so both engines resolve the same canonical `PrintConfig.cpp` defaults
  while the port omits the keys and resolves its own defaults.
- **Models / scripts (not committed):** `target/rule8/pkt46/generate_models.py`
  builds `box_6layers.3mf` (20x20x1.2 mm) and `wedge_step.3mf` (20 mm wide,
  flat to z 0.4 then slope to x=12 at z=1.6); driver
  `target/rule8/pkt46/run_rule8.py`; results `target/rule8/pkt46/results.json`.
- **Common geometry:** 0.42 mm role line widths, 2 wall loops, 15% rectilinear
  sparse infill, no skirt/brim/support/prime tower/elefant-foot/arc fitting.
- **Commands:** Orca `orca-slicer.exe --slice 0 --load-settings "<machine>;
  <process>" --load-filaments "<filament>" --arrange 0 --outputdir <case>
  <common flags> <case flags> <model>`; port `pnp_cli.exe slice --model <model>
  --config <case config.json> --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events --output <case>/plate_1.gcode`.

| Case | OrcaSlicer 2.5.1 measured | PnP port measured | Verdict |
|---|---|---|---|
| H1 `box6` 0.2 mm, `ensure=none`, k=1/1, thickness 0.6/0.6 | Bottom surface z0.2 904.8; Internal solid z0.4–1.0 904.3 each; Top surface z1.2 982.8 | Bottom z0.2 901.8; Internal solid z0.4–1.0 881.0 each; Top z1.2 901.8 | Match: both thickness arms extend 1 -> 3 solid layers each (all 6 layers solid); lengths differ by pre-existing wall/inset geometry |
| H2 `box6` 0.2 mm, `ensure=none`, k=1/1, thickness 0/0 | Bottom z0.2 904.8; Sparse z0.4–1.0 166.7 each; Top z1.2 982.8 | Bottom 901.8; Sparse z0.4–1.0 132.9 each; Top 901.8 | Match role/Z sets (count floor only: 1 top, 1 bottom, 4 sparse); pre-existing sparse line-length delta |
| H3 `box6` 0.2 mm, `ensure=none`, k=3/3, default thickness (Orca explicit 0.6/0) | Bottom z0.2; Internal solid z0.4–1.0 904.3 each; Top z1.2 | Bottom z0.2; Internal solid z0.4–1.0 881.0 each; Top z1.2 | Match 3-layer shells; identical to H4 in both engines -> default thickness is identity on 0.2 mm layers |
| H4 same as H3 with thickness 0/0 | Same as H3 (904.3 / 904.3) | Same as H3 (881.0 / 881.0) | Match; H3 == H4 per engine |
| H5 `box6` 0.1 mm (12 layers), `ensure=none`, k=3/3, default thickness (Orca explicit 0.6/0) | Bottom z0.1 851.9; Internal solid z0.2–0.3 854.0; Sparse z0.4–0.5 154.2; z0.6 Internal solid 71.8 + Sparse 144.1; z0.7 Internal Bridge 756.4; z0.8–1.1 Internal solid 854.0; Top z1.2 927.3 | Bottom z0.1 846.2; Internal solid z0.2–0.3 827.0; Sparse z0.4–0.5 131.9; z0.6 Sparse 131.9; z0.7 Internal Bridge 701.3; z0.8–1.1 Internal solid 827.0; Top z1.2 846.2 | Match: default top 0.6 extends top shell to 6 layers (z0.7–1.2) while bottom stays 3 (z0.1–0.3); role/Z sets match every layer; z0.6 lacks the known canonical `bridge_over_infill` ensuring ring (71.8) — pre-existing packet-45 gap; lengths differ pre-existing |
| H6 `box6` 0.1 mm (12 layers), `ensure=none`, k=1/1, thickness 1.2/1.2 | Bottom z0.1 851.9; Internal solid z0.2–1.1 854.0 each; Top z1.2 927.3 | Bottom z0.1 846.2; Internal solid z0.2–1.1 827.0 each; Top z1.2 846.2 | Match: both thickness arms extend to all 12 layers solid |
| V0 `box6` 0.2 mm, `ensure=ensure_all`, k=1/1, top thickness 0.6 bottom 0 | Bottom z0.2; Sparse z0.4; z0.6 Internal solid 71.9 + Sparse 149.1; z0.8 Internal Bridge 757.6; z1.0 Internal solid 904.3; Top z1.2 | Bottom z0.2; Sparse z0.4; z0.6 Sparse 132.9; z0.8 Internal Bridge 704.2; z1.0 Internal solid 881.0; Top z1.2 | Match sparse -> solid transition on z0.8/z1.0 from the vertical-projection thickness arm; z0.6 ensuring ring absent (known gap) |
| V0b same as V0 thickness 0/0 | Sparse z0.4–1.0 166.7; Bottom z0.2; Top z1.2 | Sparse z0.4–1.0 132.9; Bottom z0.2; Top z1.2 | Match; V0 vs V0b confirms the thickness arm causes the transition |
| V1 `wedge_step`, `ensure=ensure_all`, k=1/1, top thickness 0.6 bottom 0 | z0.4 Internal solid 132.7 + Sparse; z0.6 Internal Bridge 120.2 + Top 91.6 + Sparse; z0.8 Internal solid 78.2 + Top + Sparse; z1.0 Bridge 123.8 + Internal solid 38.5 + Top + Sparse; z1.2 Bridge 453.1 + solid 38.8 + Top; z1.4 solid 515.7 + Top; z1.6 Top 606.1 | z0.4 Internal solid 127.1 + Sparse; z0.6 solid 128.1 + Sparse + Top 30.2; z0.8 solid 128.1 + Sparse + Top; z1.0 solid 128.1 + Sparse + Top 30.7; z1.2 Bridge 473.5 + solid 36.5 + Top; z1.4 solid 574.1 + Top; z1.6 Top 542.8 | Thickness growth present on the same slope layers z0.4–z1.4 in both; pre-existing ensure_all vertical-shell geometry / bridge-vs-solid role split differences (packet 45 Rule 8 observation) |
| V1b same as V1 thickness 0/0 | z0.4 Internal solid 18.0 + Sparse; z0.6–1.4 Top 47.9 each + Sparse; z1.6 Top | z0.4 Internal solid 18.0 + Sparse; z0.6–1.4 solid 17.8 + Top 30.2 + Sparse; z1.6 Top | Both engines show strictly more solid on z0.4–z1.4 in V1 than V1b; pre-existing vertical-shell shape delta |

Rule 8 observations (all pre-existing, outside this packet's key semantics):
(1) absolute extrusion lengths differ by the known wall/inset and rectilinear
sparse-line geometry differences (e.g. port sparse 132.9 vs Orca 166.7 mm);
(2) Orca's `ensure_all` wedge per-layer split differs from the port's vertical
shell projection (packet 45 closure recorded the same); (3) Orca's z0.6
`bridge_over_infill` ensuring ring (71.8 mm) is not emitted by the port
(packet 45 Rule 8 observation #3); (4) internal-bridge routing differences on
the wedge remain DEV-190/packet-45 scope.

### Mandatory Visual Debugger v2 self-QA

Review artifacts (not committed): 30 files under
`D:\slicerProject\review_artifacts\gcode\pkt46-*.gcode` — 10 PnP outputs
(`pkt46-box6-*.gcode`, `pkt46-wedge-*.gcode`), 10 raw OrcaSlicer exports
(`pkt46-orca-*.gcode`), and 10 marker-translation-only copies
(`pkt46-orca-*-v2.gcode`: `; CHANGE_LAYER` -> `;LAYER_CHANGE`, `; Z_HEIGHT:` ->
`;Z:`, `; FEATURE:` -> `;TYPE:`; no motion line altered). Comparison outputs:
`D:\slicerProject\review_artifacts\visual_debug_v2_pkt46` plus per-case
siblings `visual_debug_v2_pkt46_{thick0,thin_default,ensure_all,wedge_ensure_all}`.

Actual CLI syntax (the installed `pnp_cli` accepts `--out` and
`--views`; `cross_section` is the XZ section at `--slice-y mid`):

`pnp_cli.exe visual-debug compare --pnp <pnp.gcode> --ref <orca-v2.gcode> --out <dir> --layers <l> --views shaded_beads,cross_section,isometric_3d`

Results inspected directly (`compare_summary.md` + PNGs):

- **H1 thick 0.6 (`visual_debug_v2_pkt46`, layers 0/2/5, 3 views, 9 rows):**
  IoU 98.97–99.57 %, PnP-only <=1.14 %, Orca-only <=0.24 %, ΔZ 0.000 mm,
  **0 warnings**. Coverage-diff panels are green with only sub-bead corner
  slivers; both engines show the same full solid infill on layer 2.
- **H2 thick 0 (`visual_debug_v2_pkt46_thick0`, layers 2/5):** layer 5 top
  IoU 99.06–99.57 %; layer 2 sparse-shaded 39.94 % / 30.23 % Orca-only warning
  because PnP's pre-existing rectilinear sparse line spacing/phase differs from
  Orca (cross_section 99.12 %, isometric 99.55 %, same part footprint). Not a
  thickness defect.
- **H5 thin 0.1 mm default (`visual_debug_v2_pkt46_thin_default`, layers
  3/6/8):** layer 3 sparse 43.68 % shaded warning from pre-existing sparse
  angle/phase (cross_section 99.67 %, isometric 99.72 %); layer 6 (z0.7
  thickness-extended solid/internal bridge) **99.99 % shaded**, 99.54 %
  cross-section, 99.74 % iso; layer 8 (z0.9 depth-4 internal solid) **99.05 %**
  shaded, 99.57 % cross-section, 99.75 % iso. Before the `project_shadow`
  shrink fix these two layers were 86.49 % / 13.51 % Orca-only gap and 94.93 %
  / 5.04 % gap; the fix was verified by rerunning this comparison and reading
  the regenerated PNGs (coverage diff fully green on layer 6).
- **V0 ensure_all (`visual_debug_v2_pkt46_ensure_all`, layers 2/3/4):** layer 2
  sparse 39.55 % shaded warning (pre-existing sparse layout); layer 3 (z0.8
  internal bridge from thickness arm) 98.04–99.56 %; layer 4 (z1.0 solid)
  98.62–99.57 %.
- **V1 wedge ensure_all (`visual_debug_v2_pkt46_wedge_ensure_all`, layers
  1/4/7):** layer 7 top 99.13–99.59 %; layers 1/4 carry pre-existing
  sparse/vertical-shell geometry warnings (58.06 % / 62.38 % shaded) and the
  known `Internal bridge` move-count ratio warning 0.32x — all pre-existing
  ensure_all/infill-bridge divergences recorded above, not introduced by this
  packet.

### Deviations

- **DEV-249** (`docs/DEVIATION_LOG.md`): (a) `PrintObject::infill` thickness
  scatter non-borrow (current canonical has none); (b) spiral-mode
  `LayerRegion::make_perimeters` / `PrintObjectSlice.cpp` gate non-borrow
  (`spiral_mode` out of scope); (c) `Print.cpp` reslice-invalidation entries
  ride ticket 124. Also records the reconciliations above (extensions carrier,
  `denied_scopes`, min-bound enforcement, vertical-shell thickness arms,
  padding-twin replacement, and the `project_shadow` shrink removal).

### Verification gates

All commands ran to exit 0 on the final tree unless noted:

- `cargo xtask build-guests --sync-locks` — exit 0 (64 lockfiles synced, 27 root workspace members skipped; locks carry crates.io `bitflags 2.13.3`).
- `cargo xtask build-guests` — exit 0; `cargo xtask build-guests --check` — exit 0 (fresh, re-run after `cargo xtask fmt` whitespace change).
- `cargo xtask gen-config-docs` / `--check` — exit 0 (725 module keys, 222 host keys, 35 Orca deviations).
- `cargo xtask check-literals` — exit 0 (0 violations, watchlist 259 types).
- `cargo xtask check-test-quality` — exit 0 (0 findings, enforce mode).
- `cargo xtask check-fmt` — exit 0 (97 packages clean).
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0 (pre-existing `slicer-wasm-host` wasm warnings only).
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo test -p slicer-runtime --lib shell_thickness_extends_projection_past_count` — 1 passed.
- `cargo test -p slicer-runtime --lib shell_thickness_defaults_are_identity` — 1 passed.
- `cargo test -p slicer-runtime --lib shell_thickness_bypasses_locked_paths` — 1 passed.
- `cargo test -p slicer-runtime --lib shell_classification` — 1 passed.
- `cargo test -p slicer-runtime --lib slice_postprocess_prepass` — 29 passed.
- `cargo test -p slicer-runtime --lib` — 182 passed.
- `cargo test -p slicer-runtime --test unit` — 109 passed (includes `packet46_shell_thickness_rows_match_host_runtime_declarations`).
- `cargo test -p slicer-runtime --test executor -- prepass_slice_and_shell` — 15 passed.
- `cargo test -p slicer-runtime --test executor -- slice_postprocess_commit` — 11 passed.
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test registry_assembly_tdd --lib` — 13 + 34 + 16 + 10 passed.
- `cargo test -p slicer-ir` — 28 test binaries passed, 0 failed.
- `cargo test -p slicer-gcode --lib` — 45 passed.
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd` — 33 passed, 2 pre-existing red (`wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers`: Z regression 0.8 -> 0.6; `wedge_per_region_config_delivery_structural_canary`: 241 vs 240 inner-wall loops; both in the declared expected-to-fail MVP gate and unrelated to the changed files).
- `cargo test -p slicer-runtime --test contract -- resolved_config_view` — 6 passed, 2 pre-existing red module-source census checks (`guest_config_literal_fallback_census_is_zero`, `guest_config_reads_are_declared`; residuals live in untouched `arachne-perimeters` / `classic-perimeters` sources).
- `git diff --check` — clean.
