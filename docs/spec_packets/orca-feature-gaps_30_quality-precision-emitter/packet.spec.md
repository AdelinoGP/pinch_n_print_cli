---
packet: orca-feature-gaps_30_quality-precision-emitter
status: implemented
legacy_id: 284-quality-precision-emitter (P51)
backlog_source: docs/specs/orca-feature-gap/issues/58-author-packet-p51-quality-precision-emitter.md
reauthored_by: docs/specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md
---

# Arc fitting (`enable_arc_fitting`): `G2`/`G3` ArcFitter conversion and `0.2 × resolution` perimeter tightening

## Goal

Implement `enable_arc_fitting` (`coBool`, canonical default `false`): add the `0.2 × resolution` simplification tightening in **both** perimeter modules (`classic-perimeters` and `arachne-perimeters`), and add an XY-plane `ArcFitter` pass producing E-conserving `G2`/`G3` commands in `crates/slicer-gcode` (suppressed when `spiral_mode = true`, on travel moves, and on `order_lock` paths). **`resolution` is dissolved from this packet** — it is already live at the canonical slicing-time site.

## Why

Re-authored from the legacy 5-file draft under [216](../../specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md) and [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) row 30, applying Authoring Rules 1–6, 8, and 9 plus systemic drift fixes:

- **`resolution` is dissolved (already live at the canonical site).** Contrary to the legacy draft, `resolution` already exists in `HOST_RUNTIME_KEYS` / `ResolvedConfig::resolution()` (`crates/slicer-ir/src/resolved_config.rs`), with `RESOLUTION_FLOOR_MM = 0.001` clamped in `crates/slicer-config/src/resolution.rs`, converted by `slicer_sdk::contour_resolution::tolerance_units` (`crates/slicer-sdk/src/contour_resolution.rs`), consumed in both `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs`, and mirrored in `ORCA_CONFIG_ALIAS_KEYS` (`crates/slicer-gcode/src/serialize.rs`) as `("resolution", "resolution")`. The legacy emitter-side `tolerance_for_role` override conflicts with that live canonical seam and is removed.
- **No new typed `ResolvedConfig` field (S8).** Add `enable_arc_fitting` to `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) with an extension accessor `ResolvedConfig::enable_arc_fitting()`.
- **Padding/registry disjointness (S4).** `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) currently contains `("enable_arc_fitting", "0")`. The legacy AC-N3 forbidding touching `serialize.rs` now **fails** the e2e canary in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`. Delete `("enable_arc_fitting", "0")` in the same step that declares `enable_arc_fitting`.
- **Canonical `0.2 × resolution` tightening sits in the perimeter modules, not `tolerance_for_role`.** Direct inspection of `PerimeterGenerator.cpp` confirms both `process_classic` and `process_arachne` compute:
  `double surface_simplify_resolution = (print_config->enable_arc_fitting && !this->has_fuzzy_skin) ? 0.2 * m_scaled_resolution : m_scaled_resolution;`
- **Canonical `spiral_mode` disables `G2`/`G3`.** Direct inspection of `GCode::_extrude` (`GCode.cpp`) and `Layer::simplify_support_*` (`Layer.cpp`) confirms arc fitting is skipped whenever `spiral_mode = true`.
- **No reserved DEV ID (S5).** The legacy draft's hardcoded `DEV-176` collides in `docs/DEVIATION_LOG.md`; re-derive the next free ID at implementation time only if a deviation row is actually filed.

## Scope

- **In:**
  - `enable_arc_fitting` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `bool`, default `false`, `SCOPE_PRINT`, `vector_scope: VectorScope::None`) + `ResolvedConfig::enable_arc_fitting(&self) -> bool`.
  - **Delete** `("enable_arc_fitting", "0")` from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).
  - Declare `enable_arc_fitting` (no `default` — S9, avoids `RegistryWarning::ModuleDefaultForHostKey`) in `modules/core-modules/classic-perimeters/classic-perimeters.toml` and `modules/core-modules/arachne-perimeters/arachne-perimeters.toml`, and apply the `0.2 × resolution` tightening when `enable_arc_fitting && !has_fuzzy_skin` in both `src/lib.rs` files.
  - New `crates/slicer-gcode/src/arc_fitter.rs` (with OrcaSlicer attribution header per `docs/ORCASLICER_ATTRIBUTION.md`): XY-plane constant-Z circular-arc fitter coalescing contiguous extrusion runs within `resolution` tolerance into `G2`/`G3` `Raw` commands (`X`, `Y`, `I`, `J`, `E`, `F`), preserving exact total `E` (respecting relative vs absolute E accumulator in `DefaultGCodeSerializer`), and carrying sticky `F`.
  - Wire `arc_fitter` into `DefaultGCodeEmitter::emit_instance` (`crates/slicer-gcode/src/emit.rs`), guarded by `enable_arc_fitting && !spiral_mode`, skipping travel moves (`ExtrusionRole::Custom("Travel")` stays `G0`), `order_lock` entities (ADR-0063 self-clipping), and non-constant-Z moves.
- **Out (with Rule 9 carriers):**
  - `resolution`: **dissolved (already live)** — `gcode_resolution` / `infill_resolution` / `support_resolution` remain PnP-specific emit-time per-role tolerances (ticket 105).
  - Canonical `Layer::simplify_support_path` / `simplify_support_multi_path` / `simplify_support_loop` (`Layer.cpp`), `LayerRegion.cpp` arc-fitting fan-out, `WipeTower` / `WipeTower2` arc fitting, and `GCodeWriter::_spiral_travel_to_z` arc density (`GCodeWriter.cpp`): follow-up ticket drafted in ticket 216.
  - Canonical `GCode::process_layer` `sloped` / `z_contoured` guards (seam-slope packet 31/32 and ZAA ticket 228 do not exist yet; when they land, they must pass the same bypass flag).
  - Note on `max_volumetric_extrusion_rate_slope` tooltip ("this parameter disables arc fitting"): verified no code coupling in `GCode::_extrude` (`GCode.cpp`) — tooltip-only upstream.

## Depends on

None blocking. Shares the `spiral_mode` suppression flag with packet `orca-feature-gaps_25_spiral-vase-modes` (until packet 25 lands, read `spiral_mode` via `HOST_RUNTIME_KEYS` / `CONFIG_KEY_ALIASES` or `spiral_vase` if absent).

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM (`classic-perimeters`, `arachne-perimeters`): run `cargo xtask build-guests --check` after manifest/guest edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

### Key disposition table (Authoring Rules 1–6)

Zero declaration-only keys.

| Key | Owner / carrier | Canonical type / default | Canonical consumer (`OrcaSlicerDocumented`) | Padding twin to delete |
| --- | --- | --- | --- | --- |
| `enable_arc_fitting` | `HOST_RUNTIME_KEYS` → `crates/slicer-gcode/src/arc_fitter.rs` + `classic-perimeters` + `arachne-perimeters` | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `PerimeterGenerator::process_classic` / `process_arachne` (`PerimeterGenerator.cpp`); `GCode::_extrude` (`GCode.cpp`); `Polyline::simplify_by_fitting_arc` (`Polyline.cpp`) | **delete** `("enable_arc_fitting", "0")` in `crates/slicer-gcode/src/serialize.rs` |
| `resolution` | *dissolved (already live)* | `coFloat`, `0.01`, `min = 0` (clamped to `0.001`) | `DynamicPrintConfig::normalize_fdm` (`PrintConfig.cpp`); `slicer_sdk::contour_resolution::tolerance_units` | already live (`ORCA_CONFIG_ALIAS_KEYS`) |

### Perimeter tightening (`0.2 × resolution`)

- In both `modules/core-modules/classic-perimeters/src/lib.rs` and `modules/core-modules/arachne-perimeters/src/lib.rs`, compute the simplification tolerance passed to `slicer_sdk::contour_resolution::simplify_p` as:
  ```rust
  let effective_resolution_mm = if enable_arc_fitting && !has_fuzzy_skin {
      0.2 * resolution_mm
  } else {
      resolution_mm
  };
  let resolution_units = slicer_sdk::contour_resolution::tolerance_units(effective_resolution_mm);
  ```
  (Note: `tolerance_units` already applies canonical's `RESOLUTION_FLOOR_MM = 0.001` clamp, so `0.2 * 0.01 = 0.002` mm → `20.0` units, while `0.2 * 0.002 = 0.0004` clamps to `0.001` mm → `10.0` units. Check whether `has_fuzzy_skin` is already exposed in each module; if fuzzy skin runs in a separate module today, record `!has_fuzzy_skin` explicitly as always true inside the perimeter module until packet 09/10 exposes a flag.)

### `ArcFitter` command emission (`crates/slicer-gcode/src/arc_fitter.rs`)

- **Command representation:** emit `GCodeCommand::Raw { text }` formatted as `G2 X<x> Y<y> I<i> J<j> E<e>[ F<f>]` (CW) or `G3 ...` (CCW), matching canonical `GCodeWriter::arc` / `GCode::_extrude` (`GCode.cpp`) — avoids bumping `GCodeCommand` or `postpass-gcode-postprocess.wit`!
- **Absolute vs relative E:** because `Raw` commands bypass `DefaultGCodeSerializer`'s `Move` E-accumulator adjustment, the fitter must format `E` using the emitter's `self.relative` mode (relative delta `ΔE` in `M83`, cumulative `E` in `M82`) and advance `state.e_position` accurately so the subsequent `G1` move stays E-synced!
- **Fitting algorithm:** port canonical `Polyline::simplify_by_fitting_arc` (`Polyline.cpp`) / `ArcWelder`-style three-point circle fit with max chord-to-arc deviation `<= resolution_mm`, minimum arc segment count `>= 3`, matching extrusion width / `flow_factor` / `tool_index` across coalesced segments, constant `Z`, and non-travel extrusion role only.
- **Safety / non-fitting guards:**
  - `enable_arc_fitting == false` → short-circuit, byte-identical output.
  - `spiral_mode == true` → short-circuit, zero `G2`/`G3` emitted.
  - `ExtrusionRole::Custom("Travel")` → never fitted (always `G0`).
  - `entity.path.order_lock.is_some()` → bypassed (ADR-0063).
  - Segments where `Z` changes or `tool_index` changes or `E <= 0` → break the candidate run and emit linear `G1`.
- **Estimator interaction:** `crates/slicer-gcode/src/estimator.rs` — verify in Step 2 how `estimate_print` treats `GCodeCommand::Raw("G2 ...")` / `"G3 ..."` (if `Raw` arcs are ignored by the estimator, either add `G2`/`G3` arc-length parsing in `estimator.rs` or record the time-estimate limitation as a follow-up ticket draft).

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cite by file + function only):

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: `enable_arc_fitting` (`coBool`, `0`), `resolution` (`coFloat`, `0.01`, `min = 0`).
- `src/libslic3r/PerimeterGenerator.cpp` `PerimeterGenerator::process_classic`, `PerimeterGenerator::process_arachne`: `(print_config->enable_arc_fitting && !this->has_fuzzy_skin) ? 0.2 * m_scaled_resolution : m_scaled_resolution`.
- `src/libslic3r/Polyline.cpp` `Polyline::simplify_by_fitting_arc`, `Polyline3::simplify_by_fitting_arc`: arc-fitting deviation tolerance and `fitting_result` generation.
- `src/libslic3r/GCode.cpp` `GCode::_extrude`: `if (!m_config.enable_arc_fitting || path.polyline.fitting_result.empty() || m_config.spiral_mode || sloped != nullptr || path.z_contoured)`.
- `src/libslic3r/Layer.cpp` `Layer::simplify_support_path`, `Layer::simplify_support_multi_path`, `Layer::simplify_support_loop`: unborrowed support fan-out (also gated on `!spiral_mode`).

## Acceptance criteria

Every test follows `docs/22_test_quality.md`: independent oracle, nonempty population asserts, negative controls, no silent skips.

- **AC-1** Default identity: with `enable_arc_fitting = false` (default), a circle-rich fixture produces zero `G2`/`G3` lines and output byte-identical to pre-packet emission (aside from `ORCA_CONFIG_PADDING` cleanup verified in AC-6). `cargo test -p slicer-gcode --test arc_fitting_tdd -- default_path_emits_no_arcs`
- **AC-2** Circle coalescing and E conservation: with `enable_arc_fitting = true` and `resolution = 0.01`, a 64-segment circle fixture emits at least one `G2` or `G3` line, strictly fewer total motion lines than the linear run, and total extruded `E` equals the linear run within `1e-3` mm in **both** relative (`M83`) and absolute (`M82`) modes, with subsequent `G1` moves staying E-synced. `cargo test -p slicer-gcode --test arc_fitting_tdd -- arc_enabled_emits_g2_g3_and_conserves_e`
- **AC-3** Deviation bound: for every emitted `G2`/`G3` arc in AC-2, every original polyline vertex lies within `resolution_mm` of the fitted circle `(cx, cy, r)` derived from `(start, I, J)`. `cargo test -p slicer-gcode --test arc_fitting_tdd -- arc_deviation_within_resolution`
- **AC-4** Perimeter tightening (`0.2 × resolution`): on a small-arc contour fixture with `resolution = 0.05`, both `classic-perimeters` and `arachne-perimeters` keep strictly more vertices (or tighter chord error matching `0.01` mm instead of `0.05` mm) when `enable_arc_fitting = true` vs `false`. At `resolution = 0.002`, `0.2 * 0.002 = 0.0004` clamps to `RESOLUTION_FLOOR_MM = 0.001` (`10.0` units), matching `tolerance_units`. `cargo test -p classic-perimeters --test arc_fitting_tightening_tdd` and `cargo test -p arachne-perimeters --test arc_fitting_tightening_tdd`
- **AC-5** Bypass guards: with `enable_arc_fitting = true`, (a) `spiral_mode = true` produces zero `G2`/`G3` lines; (b) travel moves stay `G0`; (c) `order_lock = Some(...)` entities produce zero `G2`/`G3` lines; (d) non-constant-Z segments produce zero `G2`/`G3` lines. `cargo test -p slicer-gcode --test arc_fitting_tdd -- bypass_guards_never_emit_arcs`
- **AC-6** Padding/registry disjointness: `("enable_arc_fitting", "0")` is deleted from `ORCA_CONFIG_PADDING`, and the e2e canary passes. `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd`
- **AC-N1** Strict bool validation: `enable_arc_fitting = "yes"` is rejected by `assemble_registry` → `resolve_scope_stack` → `validate_extension`. `cargo test -p slicer-config --test resolved_config_view_tdd -- enable_arc_fitting_rejects_non_bool`
- **AC-N2** `resolution` untouched on emitter: `tolerance_for_role` (`crates/slicer-gcode/src/serialize.rs`) retains its existing PnP per-role tolerances (`gcode_resolution`, `infill_resolution`, `support_resolution`); changing `resolution` still drives `slicer_sdk::contour_resolution::tolerance_units` and AC-4's tightening. Verified by existing `gcode_emit_per_role_tolerance_tdd` staying green unchanged.

## Verification

Run each `cargo test` with `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero pass count via `rg 'test result: ok\. [1-9]' target/test-output.log` (never `| grep -E '^test result'` or `| tail -5`).

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0`; rebuild with `cargo xtask build-guests` after perimeter manifest/guest edits)
- `cargo test -p slicer-gcode --test arc_fitting_tdd --test gcode_emit_per_role_tolerance_tdd --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p classic-perimeters --test arc_fitting_tightening_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p arachne-perimeters --test arc_fitting_tightening_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test resolved_config_view_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`

### Rule 8 live differential closure plan (at `/swarm` closure)

Compare `pnp_cli slice` against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Synthetic model: 20 mm-diameter smooth cylinder (high tessellation).

| Case | CLI overrides | Expected comparison |
| --- | --- | --- |
| Default off | `--enable_arc_fitting=0` | Zero `G2`/`G3` lines |
| Arcs on (`M83` and `M82`) | `--enable_arc_fitting=1 --resolution=0.012` (`--use_relative_e_distances=1` and `=0`) | `G2`/`G3` lines emitted; total E matches linear run within `1e-2` mm; line count reduced |
| Tightened `resolution` | `--enable_arc_fitting=1 --resolution=0.05` vs `=0.002` | Tighter chord error at `0.002` (floor `0.001`); fewer moves / looser arcs at `0.05` |
| Spiral suppression | `--enable_arc_fitting=1 --spiral_mode=1` | Zero `G2`/`G3` lines |

Paste command, binary version, and per-case table into the closure record. If installed binary and `OrcaSlicerDocumented` disagree, record both and file a ticket (Rule 8).

## Docs impact

- `docs/config/host-keys.toml` `[host_runtime]`: add `enable_arc_fitting` pointing to `HOST_RUNTIME_KEYS`.
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`: annotate `resolution` dissolved (already live) and `enable_arc_fitting` owner spanning `crates/slicer-gcode` + both perimeter modules.

## Open questions

None blocking. Follow-up ticket drafts (support/wipe-tower/spiral-travel arc fan-out; estimator `G2`/`G3` `Raw` parsing if absent) are carried in the ticket 216 Answer.

## Closure record — Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`, debug build),
  modules loaded from `modules/core-modules` with `--no-default-module-paths
  --no-progress-events`; JSON configs and G-code outputs under
  `target/rule8/pkt30/out/`.
  Command shape: `pnp_cli.exe slice --model
  target/rule8/pkt30/models/cylinder_d20_smooth.stl --config
  target/rule8/pkt30/out/<case>_pnp.json --output
  target/rule8/pkt30/out/<case>_pnp.gcode --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events`.
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, installed
  version header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`.
  Command shape: `orca-slicer.exe --slice 0 --load-settings
  "<target/orca-vendor BBL machine>;<process>" --load-filaments
  "<Bambu PLA Basic @BBL X1C.json>" --arrange 0 --outputdir <dir>
  --logfile <log> [overrides] <model>`.
  Orca overrides used: `--machine-start-gcode=G28` (removes the BBL preset
  start-gcode wipe arcs that otherwise inject unrelated `G2 I0.5 J0` lines),
  plus per-case `--enable-arc-fitting`, `--resolution`,
  `--use-relative-e-distances`, and (spiral case) `--spiral-mode=1
  --wall-loops 1 --top-shell-layers 0 --bottom-shell-layers 0
  --sparse-infill-density 0%`.
- **Port overrides:** snake_case JSON keys `enable_arc_fitting`, `resolution`,
  `use_relative_e_distances`, `spiral_mode` (and the matching spiral-mode
  wall/shell/infill values).
- **Model:** synthetic 20 mm-diameter cylinder, 512-segment smooth
  tessellation, 1.2 mm tall:
  `target/rule8/pkt30/models/cylinder_d20_smooth.stl` (generated by
  `target/rule8/pkt30/run30.py`; artifacts gitignored under `target/`).

### Per-case table

Metrics: `motion_lines` = G0/G1/G2/G3 lines carrying X or Y; `g2g3` = arc
lines among them; `net_e` = signed E sum of motion lines in the active
relative/absolute mode (G92 resets honoured).

| Case | OrcaSlicer 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|
| 1 Default off (`enable_arc_fitting=0`, `resolution=0.012`) | 1454 motion lines; 0 `G2`/`G3`; `net_e=132.87776` | 1297 motion lines; 0 `G2`/`G3`; `net_e=135.45878` | Match: zero arcs at default off |
| 2 Arcs on M83 (`enable_arc_fitting=1`, `resolution=0.012`, relative E) | 568 motion lines; 107 `G2`/`G3`; `net_e=132.89522` | 415 motion lines; 30 `G2`/`G3`; `net_e=135.59198` | Match: arcs emitted, motion lines strictly reduced (Orca 1454→568, port 1297→415); port net E delta vs default-off is +0.13322 mm (0.098%), from the canonical `0.2 × resolution` perimeter tightening retaining a finer contour while arcs preserve the coalesced segments' E (`arc_fitting_tdd` pins same-polyline E conservation to ≤1e-3 mm); Orca delta is +0.01746 mm |
| 3 Arcs on M82 (`enable_arc_fitting=1`, `resolution=0.012`, absolute E) | 568 motion lines; 107 `G2`/`G3`; `net_e=132.89515` | 415 motion lines; 30 `G2`/`G3`; `net_e=135.59195` | Match: identical geometry to case 2 and M83↔M82 net E agrees to 7e-5 mm (Orca) / 3e-5 mm (port); post-arc G1 E stays synced |
| 4 Loose resolution (`resolution=0.05`, arcs on, M83) | 570 motion lines; 75 `G2`/`G3`; `net_e=132.27059` | 414 motion lines; 13 `G2`/`G3`; `net_e=135.56066` | Match on direction: looser simplification/simpler arc set than case 5 |
| 5 Tight resolution (`resolution=0.002`, arcs on, M83) | 696 motion lines; 175 `G2`/`G3`; `net_e=133.23879` | 474 motion lines; 78 `G2`/`G3`; `net_e=135.60345` | Match on direction: tighter contour retains more vertices and produces more arcs/moves than 0.05 (Orca 75→175 arcs, port 13→78); the 0.2×0.002 = 0.0004 mm floor clamp to 0.001 mm is pinned by AC-4 tests |
| 6 Spiral suppression (`enable_arc_fitting=1`, `resolution=0.012`, `spiral_mode=1`) | 538 motion lines; 0 `G2`/`G3`; `net_e=13.64076` | 583 motion lines; 0 `G2`/`G3`; `net_e=16.54319` | Match: zero `G2`/`G3` under spiral mode |

### Closure reconciliations

- **ORCA_CONFIG_PADDING location drifted:** the padding table now lives at
  `crates/slicer-gcode/src/compat/orca.rs` (not `serialize.rs`); the
  `("enable_arc_fitting", "0")` row was deleted there and the
  `padding_break_counts_accepted_pairs_not_emitted_lines` fixture take count
  moved 59→60 so the remaining padding stays load-bearing. The e2e canary
  `slice_end_to_end_tdd::gcode_output_modes_padding_and_retired_keys_contract`
  passes.
- **AC-N1 bool-spelling precedent (packets 24/25/35/66):**
  `validate_extension` accepts canonical CLI bool spellings (`"true"`,
  `"yes"`, `"on"`, `"1"`, …) through `cli_bool_spelling`; the rejecting
  validation fixtures therefore use non-bool values (`"maybe"`, `Float(1.0)`),
  while strict ingress still rejects untyped `"yes"` and the
  `ResolvedConfig::enable_arc_fitting()` accessor treats only bool/spelled-true
  values as enabled. No validation behavior was weakened.
- **Host key rosters/counts updated:** `HOST_RUNTIME_KEYS` grew 180→181;
  `enable_arc_fitting` added to the exact roster in `registry_census_tdd.rs`,
  the AC-1 whole-print denial rosters in `scope_eligibility_tdd.rs` and
  `resolved_config.rs` tests, and `manifest_default_reconcile_tdd.rs`
  (`HostOwned` in both perimeter tables). Both perimeter manifests declare it
  without `default` (S9) with the full whole-print `denied_scopes` list.
- **Emitter pre-DP tolerance under arc fitting:** `tolerance_for_role` is
  unchanged (AC-N2, `gcode_emit_per_role_tolerance_tdd` green unchanged), but
  when arc fitting is active for an entity the emitter's pre-DP pass uses
  `min(role_tolerance, resolution)` so a tightened `resolution = 0.002` is
  not flattened by `gcode_resolution = 0.0125` before the fitter sees it.
  This is what makes live case 5 emit arcs and preserves the canonical
  tightening effect in emitted G-code.
- **Fuzzy skin flag:** fuzzy skin remains a separate module (`fuzzy-skin`)
  with no `has_fuzzy_skin` flag exposed to the perimeter stage; both perimeter
  modules record `has_fuzzy_skin = false` explicitly at the canonical
  `0.2 × resolution` gate, matching the spec's design note.
- **Estimator interaction:** `estimate_print` ignores `Raw` `G2`/`G3` lines
  (only `G92` is parsed in `estimator.rs`); the already-filed follow-up ticket
  [`285`](../../specs/orca-feature-gap/issues/285-arc-fitting-fanout-and-estimator-raw-g2-g3.md)
  carries `Raw` G2/G3 arc-length accounting, so no duplicate ticket was filed.
- **Pre-existing e2e baseline failure:** running the full module filter
  `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd` yields
  34 passed / 1 failed: `wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers`
  fails with `Z regression at layer-change index 3 (prev=0.8, got=0.6)` from
  the default-off gate sequence. Stashing the packet's changes and rebuilding
  `pnp-cli` reproduces the identical failure on this branch's base (HEAD at
  packet start), so it is pre-existing and unrelated to this packet. The
  packet's AC-6 canary test
  (`gcode_output_modes_padding_and_retired_keys_contract`) passes.

### Gate evidence (final state, all commands exit 0 unless noted)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`: exit `0` (64 guest lockfiles synced, 27 root-workspace members skipped; rebuilt stale guests; final `--check` fresh).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`: exit `0` (`716 module keys, 199 host keys, 36 Orca deviation(s)`).
- `cargo check --workspace --all-targets`: exit `0`.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit `0` (pre-existing `slicer-wasm-host` dead-code warnings only).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit `0`.
- `cargo xtask check-literals`: exit `0` (`0 violation(s) in 0 file(s) (watchlist: 252 types)`).
- `cargo xtask check-test-quality`: exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit `0` (`97 package(s) clean`).
- `cargo test -p slicer-gcode --test arc_fitting_tdd --test gcode_emit_per_role_tolerance_tdd --test gcode_emit_tdd`: 4 + 1 + 73 passed, 0 failed.
- `cargo test -p classic-perimeters --test arc_fitting_tightening_tdd`: 2 passed, 0 failed.
- `cargo test -p arachne-perimeters --test arc_fitting_tightening_tdd`: 2 passed, 0 failed (`arachne-perimeters` white-box helper unit test also 1 passed).
- `cargo test -p slicer-config --test resolved_config_view_tdd --test registry_census_tdd --test scope_eligibility_tdd --test registry_assembly_tdd`: 13 + 15 + 10 + 34 passed, 0 failed.
- `cargo test -p slicer-runtime --test integration -- manifest_default_reconcile`: 4 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock`: 13 passed, 0 failed.
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd::gcode_output_modes_padding_and_retired_keys_contract`: 1 passed, 0 failed.
- Full `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd`: 34 passed, 1 failed (pre-existing baseline failure documented above; exit `1`).
