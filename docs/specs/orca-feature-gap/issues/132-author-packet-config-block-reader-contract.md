# 132 — Author packet — the CONFIG_BLOCK is a contract with OrcaSlicer's reader

Type: task
Status: resolved
Assignee: wayfinder session (ses_de48a4187ffeii1CTJtnw7OmrQ) — claimed 2026-11-27, resolved 2026-11-27
Blocked by: 154 (re-ground against `ConfigSchemaRegistry` metadata before authoring)
Map: ../map.md

## Question

Filed by ticket 112, which measured the CONFIG_BLOCK surface and found the work
larger than the padding table it was scoped to — and found a live correctness
bug on the *other* side of the seam. Read
[112](112-derive-config-block-padding-from-resolved-config.md) first; it holds
every measurement and the canonical grounding, and this ticket does not repeat
them.

Author a packet covering `serialize_config_block` / `emit_config_kv` /
`ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) as one seam: the
block is not a debug dump, it is the input to canonical
`ConfigBase::load_from_gcode_file` (`Config.cpp`), and that reader has three
behaviours this port does not currently respect.

**Half A — value spelling (the correctness half; ticket 112 rates this the
higher severity).** Canonical `ConfigOptionBool::deserialize` accepts only
`"1"` / `"0"`. The port emits word-form `true` / `false`. Under the G-code
viewer's `ForwardCompatibilitySubstitutionRule::EnableSilent`, the coBool
fallback in `ConfigBase::set_deserialize_raw` routes the value through
`ConfigHelpers::enum_looks_like_true_value`, which matches only `"enabled"` /
`"on"` — so **every `true` this port emits is read back by OrcaSlicer as
`false`**, silently, with no warning logged and the pair still counted. The
same fallback's `else` arm resets a `coEnum` with an unrecognised keyword to
`optdef->default_value`, which is what `wall_generator = Classic` (a
`format!("{:?}")` of the Rust variant, against canonical's lowercase
`classic` / `arachne`) does today. Fix the formatter, not the call sites: a
type-aware canonical serializer is the deliverable, and `SupportType::as_canonical_str`
(`crates/slicer-ir/src/slice_ir.rs`) is the in-tree precedent — the same bug was
found and fixed for `support_type` alone, and its sibling enums never got the
treatment.

**Half B — derivation and the floor.** Ticket 112's ruling: derive what can be
derived from module manifest defaults (`ConfigFieldEntry.default`, which carries
a string for *every* field type, unlike the percent-only `parsed_default`), keep
an explicitly canonically-grounded floor list for what cannot, and delete the
rows that are dead or that canonical drops. The threading is the work:
`ConfigBoundsIndex` is built from manifests and already rides `PipelineConfig`,
but `run_postpass_with_thumbnail` (`crates/slicer-runtime/src/pipeline.rs`) does
not receive it and `ThumbnailAwareSerializer` has no access to manifest state.

**Obligations the packet must carry:**

- **Measure the accepted-pair count before changing anything.** Ticket 112
  established that canonical's `key_value_pairs` counter increments **inside**
  the `try`, only after `set_deserialize` returns without throwing — so a key
  canonical does not recognise contributes **nothing** to the ≥80 floor. The
  port's current margin is therefore unknown: ticket 112 measured 96 emitted
  lines and identified 6 canonical-unknown keys among them, but did **not**
  classify the whole emitted key set, so the true accepted count is unmeasured.
  Classify every emitted key against `PrintConfigDef` and report the number
  before and after.
- **Replace the floor test with one that asserts the right quantity.** The
  existing assertion in
  `crates/slicer-runtime/tests/integration/gcode_header_thumbnail_config_blocks_tdd.rs`
  counts *lines*, not accepted pairs, so it does not test canonical's condition
  and would stay green through a regression that takes the real count below 80.
- **The anti-drift property the Q5 ruling actually wanted.** For the residual
  hardcoded floor list, a test asserting each entry is (a) a live key in
  canonical's `PrintConfigDef` and (b) declared by no loaded module — so a
  hardcoded row can never shadow a real value. That is the guarantee; "no
  hardcoded values at all" is not achievable for keys nothing in-tree owns.
- **Rule the three multi-module default disagreements** ticket 112 measured
  (`inner_wall_speed` 45/60, `line_width` 0/0.4, `outer_wall_speed` 30/60) and
  the 26 declarations carrying no `default` at all. A derivation needs a
  collision rule and a missing-default rule, and both must be honest rather than
  first-wins-by-accident.
- **The e2e canary moves.** `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`
  asserts exactly 95 distinct CONFIG_BLOCK keys. That number changes; re-derive
  it, do not guess it, and keep the assertion exact rather than loosening it to
  a range.

Not a queue key; changes no queue count. Authoring rules 1–6 bind as usual.
Ledger facts (next packet number, the 95, line counts) re-derived from disk at
authoring time.

### Premise update (applied by ticket 156, 2026-11-26; source: [154 asset § 5](./154-asset-config-scope-regrounding.md))

**Demote from a multi-crate packet to a bounded audit + direct-fix candidate**
(map rule: "Packets are for complex implementation only"). Half A already landed
(`f0d46bb4`: `1`/`0` bools, `translate_appendix_enum`, `ORCA_CONFIG_ALIAS_KEYS`,
`escape_cstyle` in `serialize_config_block`, `crates/slicer-gcode/src/serialize.rs`);
Half B mostly landed (`ConfigSchemaRegistry::config_block_map` threaded
`run_pipeline_fork` → `run_postpass_with_thumbnail` → `ThumbnailAwareSerializer`;
`assemble_registry` resolves the 3 multi-module default disagreements; the e2e
canary derives `expected` from the registry — no magic `95`). Residual scope at
claim time:

1. Measure Orca-accepted pairs against `PrintConfigDef` and fix the ≥80 floor
   gate (`gcode_header_thumbnail_config_blocks_tdd.rs` still asserts raw line
   count; `serialize_config_block`'s `emitted.len() >= 96` break counts PnP-only
   keys that canonical does not accept).
2. Add the `ORCA_CONFIG_PADDING` anti-drift test (residual rows live in
   `PrintConfigDef` and disjoint from registered keys).
3. Hygiene: `docs/03_wit_and_manifest.md` says four `config_block = false` keys —
   `silent_mode` is a fifth; the e2e canary still appends 8 historical alias
   names against `ORCA_CONFIG_ALIAS_KEYS`' 3 rows; audit `translate_appendix_enum`
   coverage for enums added since `f0d46bb4`.

Packet-standard note: if it stays a packet, it is the two-file
`docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` layout, not the legacy 5-file
form.

## Answer

**Resolved 2026-11-27 — implemented directly (no packet).** Ticket 156's
demotion held: the residual surface was a bounded audit plus one seam fix, not
new geometry, an IR field or a module. All three residual obligations are
discharged, and the seam now counts what OrcaSlicer's loader actually counts.

### 1. Accepted pairs, measured — the gate's real quantity

Canonical `ConfigBase::load_from_gcode_file` (`Config.cpp`) increments
`key_value_pairs` **after** `set_deserialize` returns; a key `PrintConfigDef`
does not declare throws `UnknownOptionException` and contributes nothing. The
comparison set is `PrintConfigDef::init_common_params` + `init_fff_params`
(747 declared keys at the pinned checkout).

Measured on the default wedge (`resources/regression_wedge.stl`, real
`pnp_cli`):

| path | keys | accepted | rejected |
|---|---:|---:|---:|
| production (`config_block_map` projection) | 241 | **184** | 57 |
| legacy typed projection (`run_pipeline_with_raw_config`) | 112 | **96** | 16 |

The 57 rejected keys are PnP-only names (`*_fill_holder`, `infill_type`,
`gcode_resolution`, `support_material`, `spiral_vase`, the `wave_overhang_*`
family, …). They are now a measured constant,
`ORCA_CONFIG_REJECTED_KEYS` (`crates/slicer-gcode/src/serialize.rs`), with
`orca_config_key_is_loadable` as the single classification predicate.

**The defect the ticket named was real and worse than "unmeasured".** The old
break was `emitted.len() >= 96`, and the integration gate counted lines. On the
legacy path the block emitted exactly 96 lines, 16 of which canonical rejects —
so the real margin over the 80-pair floor was **zero**, not 16. The loop now
breaks on `CONFIG_BLOCK_ACCEPTED_TARGET` (96 accepted pairs);
`emit_config_kv` increments that counter only for loadable keys; and the
integration gate asserts the accepted count, not the line count.

### 2. Padding: 68 → 57 rows, and disjoint from the registry

- **35 rows deleted** because a loaded module, `ResolvedConfig` typed field or
  host runtime channel declares the key: `seam_position`, `detect_thin_wall`,
  `detect_overhang_wall`, `enable_support`, `brim_width`, `skirt_loops`,
  `skirt_distance`, `sparse_infill_density`, `resolution`,
  `slow_down_for_layer_cooling`, `slow_down_layer_time`, `wall_loops`,
  `top_shell_layers`, `bottom_shell_layers`, `infill_direction`,
  `ironing_pattern`, `support_style`, `tree_support_branch_angle`,
  `tree_support_branch_diameter`, `tree_support_branch_diameter_angle`,
  `brim_object_gap`, `skirt_height`, `raft_first_layer_density`,
  `filter_out_gap_fill`, `fuzzy_skin_thickness`, `fuzzy_skin_point_distance`,
  `wipe_tower_x`, `wipe_tower_y`, `prime_tower_width`,
  `extra_perimeters_on_overhangs`, `staggered_inner_seams`,
  `wall_direction`, `wall_distribution_count`. In production those keys are
  emitted by `config_block_map` with their real effective value, so the twins
  could only fire when the real value was absent — exactly the fabricated-
  disclosure case ticket 112 warned about. `wall_generator` and `support_type`
  are host runtime keys with typed projections and were deleted on the same
  evidence.
- **`support_material` alias removed** (ticket 112's own recommendation). Bare
  `support_material` is not a `PrintConfigDef` key and `handle_legacy` does not
  rename it, so the row threw and counted toward nothing; `enable_support` is
  already disclosed under its canonical name.
- **24 neutral canonical rows added** so the residual table can carry the floor
  *plus* margin on its own: scarf-joint/precision defaults
  (`scarf_angle_threshold`, `scarf_overhang_threshold`,
  `scarf_joint_flow_ratio`, `has_scarf_joint_seam`, `seam_slope_conditional`,
  `seam_slope_entire_loop`, `seam_slope_min_length`, `seam_slope_steps`,
  `seam_slope_inner_walls`, `wipe_before_external_loop`,
  `elefant_foot_compensation_layers`, `hole_to_polyhole_twisted`,
  `ironing_inset`) and flow-ratio defaults (`print_flow_ratio`,
  `bottom_solid_infill_flow_ratio`, `first_layer_flow_ratio`,
  `outer_wall_flow_ratio`, `inner_wall_flow_ratio`, `gap_fill_flow_ratio`,
  `support_interface_flow_ratio`, `small_area_infill_flow_compensation`,
  `bridge_angle`, `top_shell_thickness`, `bottom_shell_thickness`). Without
  them the legacy path landed at **79 accepted — one below canonical's throw
  threshold**; with them it reaches the 96 target and leaves 7 rows of slack.

Every residual row is canonically grounded (value = upstream default), accepted
by the loader, and disjoint from the assembled `ConfigSchemaRegistry`. That
last property is now enforced by the e2e canary, not by inspection.

### 3. Hygiene

- `docs/03_wit_and_manifest.md` and the normative paragraph in
  `docs/02_ir_schemas.md` now say **five** `config_block = false` keys and name
  `silent_mode`; the same paragraph replaces the `emitted.len() >= 96`
  description with the accepted-pair contract.
- The e2e canary's expected alias set is derived from
  `config_block_alias_rows()` instead of eight hand-copied historical names
  (the table has held three rows, now two, since the later aliases became real
  registry keys).
- **Enum audit:** only one enum-bearing declaration was added since
  `f0d46bb4` — `prepared_plan_diagnostic` (`ea7f5cb4`), a PnP-only key
  canonical does not declare, so it needs no translation. Measured on the
  current production block: 12 enum-typed keys emitted, **0 value
  mismatches** against canonical's `enum_values` maps. `translate_appendix_enum`
  coverage is complete for the emitted surface.

### Verification

- `cargo test -p slicer-gcode` — 19 test binaries, 0 failures (34 lib tests).
- `cargo test -p slicer-runtime --test integration` — 387/387. (One run
  reported `no_linker_module_degraded_raw_output` red with the locator's
  "pnp_cli is stale" guard — an artifact-freshness message, not a logic
  failure; green after `cargo build -p pnp-cli`.)
- `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary`
  — 1/1, including the exact rejected-set equality and the padding/registry
  disjointness assertion (both fail if either table drifts).
- `cargo xtask build-guests --check` — exit 0 (EXIT_FRESH) before the e2e run.
- `cargo clippy --workspace --all-targets -- -D warnings` — clean.
- `cargo xtask check-literals` — 0 violations; `cargo xtask check-fmt` — 62/62
  packages clean; `cargo xtask check-test-quality --report` — 0 findings.
- Real-flow measurement: `pnp_cli slice --model resources/regression_wedge.stl`
  → 241-key block, 184 accepted, rejected set equals the constant.

### Ledger facts (re-derived at write time)

- `ORCA_CONFIG_PADDING` rows: **57**.
- `ORCA_CONFIG_REJECTED_KEYS` entries: **57**.
- `CONFIG_BLOCK_ACCEPTED_TARGET`: **96** (canonical floor 80 + 16).

### Residual / out of scope

- The legacy `run_pipeline_with_raw_config` path still projects only the typed
  config surface; it reaches the accepted-pair target through the residual
  table, not through a registry projection. Giving that path the registry
  projection is a pipeline-API change (no `config_block` parameter on the
  public entry point) and changes the block's key set for every embedder, so
  it is recorded rather than folded in here. The gate is proven for both
  in-tree paths; a caller that supplies no effective config at all still gets a
  loadable block, but not the margin.

