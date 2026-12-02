# Implementation Plan: inter-object block completeness

**Ordering.** 1 (plumbing proof) → 2 (emitter motion) → 3 (module manifest) → 4
(module transition) → 5 (e2e and parity) → 6 (second-lift disposition and
follow-up tickets) → 7 (docs and amendments) → 8 (Rule 8 differential and gates).

Step 1 gates Step 2: the emitter must not read `z_hop` / `retraction_*` per tool
until the plumbing is proven. Steps 3 and 4 change a guest. Rebuild with
`cargo xtask build-guests` before any runtime test, and judge staleness by the
`--check` exit code.

Every step leaves the tree compiling. Steps 2 and 4 are test-first against
hand-built fixtures. Every `cargo test` tees to `target/test-output.log`, and a
run counts only with a non-zero pass count (`rg 'test result: ok\. [1-9]'`).

**Canonical functions to read before coding (Authoring Rule 8).**

The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented`. Re-derive
the path at claim time. It is a sibling checkout, so use the shell, because the
workspace grep tool refuses paths outside the worktree.

- `src/libslic3r/GCode.cpp`:
  - `GCode::_do_export`: the by-object `finished_objects > 0` block, the
    export-start `current_object_idx = 0`, and the `gcode_flavor != gcfKlipper`
    gate on the start temperature calls.
  - `GCode::_print_first_layer_bed_temperature`, including its `#if 0`.
  - `GCode::_print_first_layer_extruder_temperatures`.
  - `custom_gcode_sets_temperature` (anonymous namespace).
  - `GCode::process_layer`'s `!first_layer && !m_second_layer_things_done` block.
  - `GCode::travel_to`, `GCode::needs_retraction` and `GCode::retract`: Step 6.
  - `GCode::set_extruder`: for F4's filing only.
- `src/libslic3r/GCodeWriter.cpp`:
  - `GCodeWriter::set_temperature`, both overloads.
  - `GCodeWriter::set_bed_temperature`.
  - `GCodeWriter::set_extruders`.
  - `GCodeWriter::lift` (Step 6).
- `src/libslic3r/PrintConfig.cpp`: `printing_by_object_gcode` and
  `current_object_idx`.
- Cite by file and function only, never by line number.

## Rule 8 differential (closure evidence, not a CI test)

**Harness.** Reuse `target/scratch/orca-diff-58/`: `run_cases.py`,
`make_models.py`, `two_cubes.3mf`, `two_cubes_multifilament.3mf`, and the staged
`target/orca-vendor` BBL presets (`Bambu Lab A1 0.4 nozzle` /
`0.20mm Standard @BBL A1` / `Bambu PLA Basic @BBL A1`). Write new evidence under
`target/scratch/orca-diff-199/`. The installed binary is
`C:\Program Files\OrcaSlicer\orca-slicer.exe`; read its version from the G-code
header, because `--version` is rejected.

**Orca side.**

```text
orca-slicer.exe --slice 0
  --load-settings "<machine>;<process>" --load-filaments "<filament>"
  --print-sequence "by object" --arrange=0 <case overrides>
  --outputdir <dir> <model>.3mf
```

`--arrange=0` is mandatory.

**Port side.** `cargo run --bin pnp_cli --release -- slice --input <same 3mf>
--output <file> --config <json>`. The JSON carries the same overrides plus the
temperatures, retraction length and retraction speed read from the Orca output's
own CONFIG_BLOCK (`nozzle_temperature_initial_layer`, the bed key the preset
resolves, `retraction_length`, `retraction_speed`). The port reproduces the
preset's values; it does not assume them.

**Cases.** For each case, compare:

- the lift Z: running max printed Z plus the incoming tool's `z_hop`;
- the boundary retract `F` and its total length;
- bed `M140` presence and de-dupe;
- nozzle spelling and value;
- the template line's text and placement.

1. **Template baseline (reproduces the user-measured run).** `two_cubes.3mf`,
   `--z-hop 0.8`, `--printing-by-object-gcode "M117 obj [current_object_idx]"`.

   Expected Orca artifacts, already measured on 2026-12-01 and saved at
   `target/scratch/orca-diff-199/out/two/plate_1.gcode`:
   - `G1 E-.63661 F1800` and a wipe `E-.16339`;
   - `G1 Z20.8`, then `M204 S10000`, `; stop printing object …` and `M625`;
   - `G1 Z21.6`;
   - `G1 X110 Y10 Z21.6`;
   - `M104 S220 ; set nozzle temperature`;
   - `M117 obj 1`;
   - `M106 S0`;
   - no `M140`.

   Port expectation:
   - a single retract of 0.8 at `F1800` (no wipe; divergence 4);
   - a Z-only travel to 20.8;
   - XY `(110, 10)` at 20.8 (no second lift; divergence 3);
   - `M104 S220 ; set nozzle temperature`;
   - `M117 obj 1`;
   - no `M140`.

   Agreement is expected on `F`, the first lift, the XY target, the nozzle line,
   the template and the bed absence. The listed deltas are expected and recorded.
2. **Temperature template.** Case 1 plus a line-leading `M104 S230` in the
   template. Use the same mechanism `run_cases.py` already uses for multi-line
   values; if the CLI cannot carry a newline, the template is `M104 S230` alone.
   Expect no automatic `M104` and the template's `M104 S230` present on both
   sides. Then repeat with `M140 S50`: both sides emit the template line and no
   automatic `M140`.
3. **Klipper bed start-sync.** Add a `slab_then_cube.3mf` to `make_models.py`: a
   20×20×0.2 mm slab as the first build item and a 20 mm cube 100 mm away in X.
   Run with `--gcode-flavor klipper`. The design's reading predicts
   `M140 S<bed> ; set bed temperature` at the boundary on both sides: under
   Klipper the start sync is skipped, and a one-layer first object never reaches
   the second-layer transition. Run `two_cubes.3mf` under Klipper as the control;
   it should have no boundary `M140` (canonical sets the bed at layer 2).
4. **Tool change across the boundary.** `two_cubes_multifilament.3mf`, with the
   second filament's `z_hop` set different from the first if the CLI accepts a
   per-filament vector. Compare:
   - nozzle spelling: canonical writes one `M104 S<t> T<n>` per used extruder,
     and the port writes the incoming tool only (divergence 1, F2);
   - the lift: running max plus the **incoming** filament's hop;
   - the absence of a same-tool retract.
5. **Non-default retraction speed.** Case 1 with a retraction speed of 40
   (pass Orca's option spelling as the CLI accepts it). Expect `F2400` on both
   sides.

Where the installed binary and the oracle source disagree, record both and file a
ticket; do not pick silently. Paste the port-vs-Orca table, with command, models,
version and per-case Agree? column, into ticket
[199](../../specs/orca-feature-gap/issues/199-inter-object-block-completeness.md)'s
Answer. Then mark 199 resolved.

## Rule 9 follow-ups

**Filing.** Each ticket is filed in Step 6 under
`docs/specs/orca-feature-gap/issues/`. Re-derive the next free number at filing:
`ls docs/specs/orca-feature-gap/issues | sed -E 's/^([0-9]+)-.*/\1/' | sort -n | tail -1`,
plus one. At authoring time the highest on disk was 202; treat that as stale.
Each ticket carries a fact re-derived at filing: a grep of the oracle and of the
tree.

1. **F1: M624 `support_object_skip_flush` mask under by-object.**

   Canonical stages the mask only when
   `m_enable_exclude_object && support_object_skip_flush` and the boundary needs
   a toolchange (`GCode::_do_export`, `_encode_label_ids_to_base64` over the
   incoming instance's labeled id). The mask is a base64 64-bit bitset over sorted
   label ids. It is emitted only inside a non-empty `filament_end_gcode` block,
   with `M625` after a non-empty `filament_start_gcode`. There is no same-tool
   mask.

   Prerequisites the port lacks:
   - (a) a Bambu/BBL G-code flavour: `GcodeFlavor` has no such variant;
   - (b) an exclude-object / labeled-instance id model, including the
     `; stop printing object` / `M625` label block measured in case 1;
   - (c) a filament-flush toolchange carrier.

   Re-derived fact to include: `rg support_object_skip_flush crates modules`
   returns only the `emit_inter_object_block` comment (no read site); ticket 203
   records the literal result.
2. **F2: multi-extruder by-object temperature fan-out.** Canonical
   `_print_first_layer_extruder_temperatures` (non-SEMM) writes `M104 S<t> T<n>`
   for every used extruder at that filament's own `nozzle_temperature_initial_layer`.
   It gates on `single_extruder_multi_material`. The port writes the incoming tool
   only, at the scalar-global value. Standby and idle temperatures stay with ticket
   139. Per-tool vector ingest follows ADR-0075.
3. **F3: the second boundary lift.** File this only if Step 6 rules the second
   lift out of scope. Measured: `G1 Z20.8` (`travel_to_z`), then
   `G1 Z21.6` / `G1 X110 Y10 Z21.6` from `GCode::travel_to`'s lift path.
4. **F4: the boundary toolchange retract/unretract pair.** Canonical brackets the
   boundary `set_extruder` with `retract_for_toolchange` and a later `unretract`.
   The port's boundary `ToolChange` is bare. `machine-gcode-emit` splices
   `filament_end_gcode` / `change_filament_gcode` immediately before every
   `ToolChange`, so an emitter `Retract` placed before the boundary `ToolChange`
   lands before `filament_end_gcode`. The ticket must read
   `GCode::set_extruder`'s interleaving before choosing an order.

Already carried, no new ticket:

- bed formula, plate temperatures and second-layer temperatures: ticket 138;
- standby and idle temperatures: 139;
- fan reset: 200;
- template conditionals: 201;
- retract `F` units: 191;
- prime-tower toolchange retract sites: draft packet
  `orca-feature-gaps_22_retraction-toolchange-restart-lift-emitter`;
- boundary wipe and firmware mode: draft packet
  `orca-feature-gaps_23_retraction-wipe-travel-firmware-emitter`.

## Step 1: Prove per-tool module keys reach the emitter's tool configs

- Objective: confirm (TDD, red first if it fails) that `tool_config:<idx>:<module key>`
  for a `path-optimization-default` key lands in the per-tool `ResolvedConfig` the
  emitter receives, before Step 2 reads it.
- Surface:
  - New `crates/slicer-runtime/tests/integration/by_object_tool_keys_tdd.rs`,
    registered with `mod by_object_tool_keys_tdd;` in
    `crates/slicer-runtime/tests/integration/main.rs`. That is an aggregated
    binary, and an unregistered file compiles to zero tests.
  - The test calls `prepare_prepass_context` (`crates/slicer-runtime/src/run.rs`)
    with:
    - the 20 mm cube from `resources/20mm_cube.obj` via `slicer_model_io::load_model`;
    - `module_dirs = [modules/core-modules]`;
    - config `tool_config:1:z_hop = Float(1.5)` and
      `tool_config:1:retraction_speed = Float(20.0)`.

    It asserts on `PrepassContext.tool_configs[&1].extensions` and
    `default_resolved_config.extensions` (AC-8). The precedent is
    `automatic_value_expansion_tdd.rs`.
- Fallback, if the per-tool half fails: do not patch around it. Stop and record
  it. The fallback design registers `z_hop`, `retraction_length` and
  `retraction_speed` as `HOST_RUNTIME_KEYS` rows (`crates/slicer-ir/src/resolved_config.rs`)
  with these settings:
  - `float`, defaults `0.4` / `0.8` / `30.0`;
  - `TOOL_CAPABLE_SCOPES`;
  - the `path-optimization-default` declarations lose their `default` (the
    `ModuleDefaultForHostKey` rule).

  Fallout of that fallback:
  - `registry_census_tdd::host_runtime_step_2a_rows_are_registered_with_option_defaults`'s
    ordered key list;
  - its `HOST_RUNTIME_KEYS.len()` pin.

  The fallback needs user sign-off, because it changes key ownership.

  If only the default-config half fails (the registry does not seed module
  defaults into `extensions`), amend AC-8's default clause to the observed
  behaviour. The emitter's constant fallbacks already cover that case.
- Verify: `cargo test -p slicer-runtime --test integration -- by_object_tool_keys 2>&1 | tee target/test-output.log`
- Done when: AC-8 passes on the production resolver with no fallback applied, or
  the fallback is approved and recorded in `packet.spec.md` § Deviations.

## Step 2: Emitter lift and boundary retract

- Objective: replace the constant lift and the hardcoded retract with canonical's
  per-tool reads.
- Surface, in `crates/slicer-gcode/src/emit.rs`:
  - New private helper `fn tool_extension_f32(&self, tool: u32, key: &str, default: f32) -> f32`,
    which reads `self.tool_configs.get(&tool)` → `extensions[key]` as
    `ConfigValue::Float`, else `self.resolved_config.extensions[key]`, else
    `default`. Add thin wrappers:
    - `z_hop_for_tool` (default 0.4);
    - `retraction_length_for_tool` (default 0.8);
    - `retraction_speed_for_tool` (default 30.0 mm/s).

    Each doc comment cites canonical `GCode::_do_export` / `GCode::retract`.
  - `emit_inter_object_block`, same-tool arm:
    `Retract { length: retraction_length_for_tool(state.current_tool), speed: retraction_speed_for_tool(state.current_tool) * 60.0, mode: Gcode }`.
    Keep the `e_position` comment. Replace the "Ticket 199 owns the real read"
    comment with the 191 unit note from the packet's Design notes.
  - Lift: `z: Some(state.max_printed_z + self.z_hop_for_tool(next_first_tool))`.
    Delete `INTER_OBJECT_LIFT_MM` and its doc comment.
  - Update the method's doc list. Item 4 now says the temperatures and template
    are spliced by `machine-gcode-emit` at the `;OBJECT:` marker. The toolchange
    arm comment names F4 (retract pair) and F1 (M624) instead of ticket 199.
  - `retract_length_for_tool` is unchanged; its remaining callers are the packet-22
    toolchange sites.
- Tests, in `crates/slicer-gcode/tests/by_object_emission_tdd.rs`:
  - New `inter_object_lift_uses_incoming_tool_z_hop` (AC-6) and
    `boundary_retract_uses_retraction_keys` (AC-7). Build the per-tool map with
    `DefaultGCodeEmitter::with_tool_configs`, setting `extensions` on a
    `ResolvedConfig` built through FRU (`..ResolvedConfig::default()`, the
    `check-literals` rule). For the `F1800` clause, serialize with
    `DefaultGCodeSerializer`.
- Fallout, in the same file:
  - `inter_object_block`: the `z == 5.6` pins become `0.6 + 0.4` (the fallback
    hop), or set `extensions["z_hop"]` in `transition_config` and use that value.
    The `retract_length = 0.6` setup becomes `extensions["retraction_length"] = 0.6`.
    The `retracts(...) == vec![(0.6, 2400.0)]` assertion becomes `(0.6, 1800.0)`.
    The E-bookkeeping arithmetic is unchanged.
  - `no_anchor_aliasing`: `vec![(0.8, 40.0), (2.0, 2400.0)]` becomes
    `vec![(0.8, 40.0), (0.8, 1800.0)]`, and its comment changes.
  - `layer_change_retract_and_zhop_reach_every_instance`: the comment naming
    "2.0 mm / 2400". Its speed-40 filter and `hop_z = 0.6` still isolate the
    row-end events, because the boundary lift is now `0.4 + 0.4 = 0.8`.
  - The module doc line "lift to the running max printed Z + 5 mm" and the
    `inter_object_block` doc comment.
  - Re-run the whole file and fix any other pin on 5.0 / 2400 found by
    `rg '5\.6|INTER_OBJECT|2400' crates/slicer-gcode/tests/by_object_emission_tdd.rs`.
- Verify:
  - `cargo test -p slicer-gcode --test by_object_emission_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-gcode --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-6 and AC-7 pass, and `rg INTER_OBJECT_LIFT_MM crates` is empty.

## Step 3: Module manifest keys

- Objective: declare the two keys the transition reads.
- Surface:
  - `modules/core-modules/machine-gcode-emit/machine-gcode-emit.toml`:
    - `[config.schema.printing_by_object_gcode]` with `type = "string"`,
      `default = ""`, `advanced = true`, `display = "Between Object G-code"`,
      `group = "Machine G-code"`, and a comment citing `PrintConfig.cpp`;
    - `[config.schema.gcode_flavor]` with `type = "string"` and **no
      `default`**, plus a comment explaining the host row and
      `ModuleDefaultForHostKey`;
    - `module.description`: twelve points.
  - `modules/core-modules/machine-gcode-emit/src/lib.rs` module doc: twelve
    registered points and four unreachable ones.
  - New `modules/core-modules/machine-gcode-emit/tests/by_object_transition_tdd.rs`
    containing `manifest_declares_by_object_keys` (AC-1), which parses the
    manifest with the `toml` dev-dependency.
- Fallout:
  - The CONFIG_BLOCK gains `; printing_by_object_gcode = ` (empty) because the
    key is now registry-declared. Canonical declares it, so it is an accepted
    pair. Run:
    - `cargo test -p slicer-runtime --test integration -- gcode_header_thumbnail_config_blocks`
    - `cargo test -p slicer-runtime --test e2e -- resolved_config_view_no_drop`

    Re-derive any count pin from the canonical declaration; never delete the
    line.
  - The registry must assemble with no `TypeDisagreement` for `gcode_flavor`
    (host `string`, module `string`).
- Verify:
  - `cargo test -p machine-gcode-emit --test by_object_transition_tdd -- manifest_declares_by_object_keys 2>&1 | tee target/test-output.log`
  - `cargo xtask build-guests`, then `cargo xtask build-guests --check` (exit 0).
- Done when: AC-1 passes, the guest is fresh, and the two CONFIG_BLOCK suites are
  green.

## Step 4: Module transition site

- Objective: splice canonical's temperatures and the template before every
  `;OBJECT:` marker after the first, and make `current_object_idx` persistent
  parser state.
- Surface, in `modules/core-modules/machine-gcode-emit/src/lib.rs`:
  - `enum InjectionSite`: add a `ByObjectTransition` variant with its `name()`
    arm. `INJECTION_POINTS` gains
    `{ config_key: "printing_by_object_gcode", site: ByObjectTransition }`
    before `machine_end_gcode`, keeping canonical emission order.
  - `site_variables`: the new site returns `&[]`, like `PrintStart`. In canonical,
    `layer_num` and `layer_z` are bound only through per-call `DynamicConfig`
    overrides (`config.set_key_value` in `GCode::process_layer` and the toolchange
    builders), never through the persistent `placeholder_parser().set`. So they
    are unbound at `printing_by_object_gcode`, and here they stay verbatim with
    the aggregated warning. The `filament_extruder_id` match gains the new arm,
    returning `None`.
  - `current_object_idx`: in `site_lookup`, insert it into every site's lookup
    from a new walk counter, after the `SITE_VARIABLES` strip. Add the name to
    `SITE_VARIABLES` so a config key of that name can never shadow it. Values are
    as specified in Design notes; `PrintStart` sees `0`.
  - `run_gcode_postprocess`:
    1. Pre-scan `multi_extruder = any ToolChange with from > 0 || to > 0`.
    2. Read `gcode_flavor` from `config.get` and classify it as klipper /
       reprapfirmware / other.
    3. Initialise `last_bed_temperature` per the Design notes.
    4. In the walk, track `current_tool` from each `ToolChange`'s `to` and count
       `;OBJECT:` markers plus per-instance `;LAYER_CHANGE`s (the second one sets
       the bed state).
    5. Before re-emitting a marker whose ordinal is 2 or more: resolve the
       template; then emit bed (unless suppressed or de-duped); then nozzle
       (unless suppressed, or `temp <= 0`); then the template (unless blank).
       All are `push_raw`. Unresolved keys go to `unresolved_per_site` at the new
       registry index.
  - New private `fn custom_gcode_sets_temperature(gcode: &str, set: u32, wait: u32, include_g10: bool) -> bool`,
    ported from canonical (porting header already present on this file). Cite
    the function name in its doc comment.
  - Push-failure codes: reuse the existing per-site `13` convention.
- Tests, in `by_object_transition_tdd.rs`: AC-2, AC-3, AC-4, AC-5 and AC-N1–AC-N4.
  Copy the `with_declared_defaults` / `run` / `raw_texts` helper shape from
  `machine_gcode_emit_tdd.rs`, and use `install_log_capture` / `take_log_messages`
  for AC-N4. Expected strings are hand-derived from `GCodeWriter::set_temperature`
  / `set_bed_temperature`'s formats.
- Fallout: none expected in `machine_gcode_emit_tdd.rs`, because no existing
  stream carries `;OBJECT:` and `[current_object_idx]` appears in no existing
  template. Re-run it to prove it.
- Verify:
  - `cargo test -p machine-gcode-emit --test by_object_transition_tdd 2>&1 | tee target/test-output.log`
  - `cargo test -p machine-gcode-emit --test machine_gcode_emit_tdd 2>&1 | tee target/test-output.log`
  - `cargo xtask build-guests`, then `cargo xtask build-guests --check` (exit 0).
- Done when: AC-2–AC-5 and AC-N1–AC-N4 pass, the existing module suite is green,
  and the guest is fresh.

## Step 5: End-to-end and integrated parity

- Objective: prove the production path (WASM guest plus emitter) and the
  integrated edition agree.
- Surface:
  - `crates/slicer-runtime/tests/e2e/by_object_emission_e2e_tdd.rs`: new test
    `by_object_transition_completes_the_block` (AC-9). It reuses `two_cube_mesh`
    / `write_config` with `("print_sequence", "\"by object\"")`,
    `("printing_by_object_gcode", "\"M117 obj [current_object_idx]\"")` and
    `("z_hop", "0.8")`. The by-layer control is the same config with
    `"by layer"`. Derive the expected lift from the emitted `;Z:` values, not
    from a constant.
  - `crates/slicer-runtime/tests/contract/integrated_parity_machine_gcode_emit_tdd.rs`
    (AC-10): extend the spec's command stream with two `;OBJECT:` markers and the
    config with `printing_by_object_gcode`.
- Fallout: `by_object_slice_emits_and_is_deterministic` and
  `by_object_keeps_shared_brim_and_skirt` must stay green. Neither pins the lift
  or the retract `F`; confirm by running them.
- Verify:
  - `cargo xtask build-guests --check` (exit 0). If the integrated-parity harness
    reports `guest artifact is stale` while `--check` exits 0, run
    `cargo xtask build-guests --force` (AGENTS.md § in-tree vs fingerprint
    staleness).
  - `cargo test -p slicer-runtime --test e2e -- by_object 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test contract -- integrated_parity_machine_gcode_emit 2>&1 | tee target/test-output.log`
  - `cargo test -p slicer-runtime --test integration -- machine_start_end_gcode_emission 2>&1 | tee target/test-output.log`
- Done when: AC-9 and AC-10 pass and the by-layer regression suites are green.

## Step 6: Second-lift disposition and follow-up tickets

- Objective: settle the measured second lift and file every Rule 9 carrier.
- Second lift:
  1. Read `GCode::travel_to`, `GCode::needs_retraction` and `GCodeWriter::lift`
     in the oracle.
  2. State the rule that produces `G1 Z21.6` after `travel_to_z(20.8)`, and write
     the arithmetic out.
  3. It is in scope only if it is a deterministic function of keys this tree
     already reads (`z_hop`, a travel-length gate) and needs no `z_hop_types` /
     `retract_lift_above` / `retract_lift_below` machinery. Packets 22 and 23
     own that machinery.
  4. If in scope: add it to `emit_inter_object_block` with its own AC, and amend
     `packet.spec.md` § Deviations.
  5. Otherwise: file F3 and leave divergence 3 recorded.
- File F1, F2, F4 (and F3 if needed) per § Rule 9 follow-ups. Re-derive each
  ticket number at filing.
- Update `emit_inter_object_block`'s comments to name the filed ticket numbers.
- Verify: `rg -n 'ticket 199' crates/slicer-gcode/src/emit.rs` is empty, and
  each filed ticket exists at the path the comments cite.
- Done when: the second lift is either built and tested or carried by F3, and
  every out-of-scope item in `packet.spec.md` § Scope names a filed ticket or a
  draft packet.

## Step 7: Docs, deviation and ADR amendments

- Objective: leave the contract documented.
- Surface (each with its packet § Docs impact check):
  - `docs/03_wit_and_manifest.md` § "Machine start / end G-code emission (packet 59)";
  - `docs/15_config_keys_reference.md` § "Custom G-code injection points"
    (prose), then `cargo xtask gen-config-docs` for the generated module table;
  - `docs/01_system_architecture.md`, the two-orders paragraph;
  - `docs/DEVIATION_LOG.md` `DEV-103`. Re-derive the highest `DEV-###` with
    `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`. Amend
    the row in place; create no new id. Then run `cargo xtask check-deviations`,
    which regenerates doc 07's Open Deviation Map **and** the doc 15 config
    tables, and finish with `cargo xtask check-deviations --check` (exit 0).
  - `docs/adr/0050-custom-gcode-architecture.md`: an amendment section;
  - `docs/adr/0051-gcode-marker-contract-ownership.md`: an amendment adding the
    `;OBJECT:` marker and its consumer row.
- Verify: every grep in packet § Docs impact passes, and
  `cargo xtask gen-config-docs --check` exits 0.
- Done when: all docs checks pass.

## Step 8: Rule 8 differential and gates

- Objective: close with canonical-equivalence evidence and green gates.
- Surface: run § Rule 8 cases 1–5. Paste the table into ticket 199's Answer and
  set its status. Record any binary-vs-source disagreement, with a filed ticket,
  in `packet.spec.md` § Deviations.
- Verify (packet § Verification):
  - `cargo build --workspace`
  - `cargo check --workspace --all-targets`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo xtask check-literals`
  - `cargo xtask check-fmt`
  - `cargo xtask check-test-quality --report` (fix or waive findings in touched files)
  - `cargo xtask gen-config-docs --check`
  - `cargo xtask check-deviations --check`
  - `cargo xtask build-guests --check` (exit 0)
  - the Steps 1–5 test commands
- Done when: every gate is green, the guest is fresh, and ticket 199's Answer
  carries the differential table.
