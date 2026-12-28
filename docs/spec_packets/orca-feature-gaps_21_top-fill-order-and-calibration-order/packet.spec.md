---
packet: orca-feature-gaps_21_top-fill-order-and-calibration-order
status: implemented
---

# Surface fill order, flow-calibration order, and order locks on every infill vector

## Goal

Make `top_surface_fill_order`, `bottom_surface_fill_order` (both `enum`) and `calib_flowrate_topinfill_special_order` drive the print order of the center-based and plane-path surface fills that packet 14 ships, held in place by `order_lock`. Bring the host's order-lock remap and validation into conformance with ADR-0062: one global tag per local tag rather than per path, applied across all four `InfillRegion` extrusion vectors.

## Why

Ticket 212 re-authors this legacy draft (queue row #6; ticket 158 row 21; systemic S3, S6 and S7). The legacy draft typed the fill-order keys as `string`, aimed its bounds ACs at the retired `ConfigBoundsIndex::check` path, used `grep -E "^test result"` verification and doc-grep ACs, and left the `"1"` bool ingestion unverified. This packet fixes all four.

**The host order-lock path is non-conformant in two ways, and the second one was not known before this re-authoring.**

1. *Sparse only.* `remap_infill_order_locks_from`, `next_global_infill_tag` and `validate_infill_order_locks` (`crates/slicer-runtime/src/layer_executor.rs`) walk `InfillRegion::sparse_infill` only. `wave-overhangs` already emits locked `BridgeInfill` into `solid_infill` (`push_solid_path` with one `OrderLockAllocator` tag per wave domain). Those tags are never remapped, so they stay invocation-local. Two `Layer::Infill` modules locking paths in the same region can therefore emit the same local tag, and once `merge_infill_ir` appends both, `coalesce_locked_candidates` (`modules/core-modules/path-optimization-default/src/lib.rs`) fuses the two blocks into one. Packet 12's `monotonic-infill`, packet 14's surface fillers and packet 64's narrow concentric override add three more such producers. The InfillPostProcess commit never validates a `solid_infill` block, so the linker could reorder one undetected.
2. *Per path, not per tag.* `remap_order_locks_to_global` (`crates/slicer-sdk/src/order_lock.rs`) assigns a fresh global tag to every locked **path**. A block of N paths sharing local tag 7 leaves the boundary as N single-path blocks. `coalesce_locked_candidates` groups by equal tag, so the optimizer may then reorder the block's paths. ADR-0062 says "paths sharing a tag … form an atomic contiguous sequence". Two executor tests pin the per-path behaviour today (`order_lock_infill_postprocess_preserves_block` and `order_lock_remap_wired_at_output_boundary` in `crates/slicer-runtime/tests/executor/order_lock_tdd.rs`). Those are self-captured baselines of a non-conformant implementation, and this packet corrects them. Widening the remap to `solid_infill` **without** this fix would split every wave-overhang block that is intact today, so the two changes land together.

Both are conformance with ADR-0062, which says the host remaps "at every output boundary" and enforces "at every mutation point". They are not ADR amendments. Per the map Notes, no ADR-AMENDED deviation is filed.

## Scope

- In:
  - `crates/slicer-sdk/src/order_lock.rs` `remap_order_locks_to_global`: map each distinct local tag in the slice to one fresh global tag, and reject a local tag that reappears after its run has ended.
  - `crates/slicer-runtime/src/layer_executor.rs`: `remap_infill_order_locks_from`, `next_global_infill_tag` and `validate_infill_order_locks` cover `sparse_infill`, `solid_infill`, `ironing` and `internal_bridge_infill`. Validation identifies blocks as maximal runs of equal tags.
  - Keys:
    - `top_surface_fill_order` and `bottom_surface_fill_order`, on `concentric-infill`, `archimedean-chords-infill` and `octagram-spiral-infill`;
    - `calib_flowrate_topinfill_special_order`, on `archimedean-chords-infill`, `octagram-spiral-infill` and `hilbert-curve-infill`.
  - Kernels:
    - `slicer_core::shortest_path::chain_polylines`, ported from `ShortestPath.cpp` `chain_polylines` (`chain_segments_greedy2` and `improve_ordering_by_two_exchanges_with_segment_flipping`);
    - `slicer_core::plane_path::restore_source_path_order`, ported from `ClipperUtils.cpp`;
    - the ordering branches of `FillPlanePath::_fill_surface_single`;
    - `slicer_core::surface_fill_order::SurfaceFillOrder`.
  - ADR-0063 self-clipping obligations for the newly locked blocks, asserted rather than assumed.
- Out:
  - Fill order for `spiralinset`, which canonical also gates on (`group_fills`): it rides [ticket 258](../../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md).
  - The calibration lock on linker-linked top fills (`rectilinear-infill`, `gyroid-infill`, `alignedrectilinear-infill`). Canonical `Fill::fill_surface_extrusion` locks *every* `erTopSolidInfill` collection (`no_sort` + `set_reverse`) when the flag is set. Those holders emit raw segments that the infill linker connects (ADR-0025), so locking them needs the linker to tag its own output. [Ticket 262](../../specs/orca-feature-gap/issues/262-calibration-lock-on-linker-linked-top-fills.md).
  - The finalization boundary. `FinalizationOutputBuilder::apply_to` (`crates/slicer-sdk/src/traits.rs`) calls `remap_order_locks_to_global` once per entity (`std::slice::from_mut`), so a multi-path block minted by a finalization module is still split per path after this packet. No in-tree finalization module mints locks. [Ticket 263](../../specs/orca-feature-gap/issues/263-finalization-boundary-splits-order-lock-blocks.md).
  - `calib_flowrate_topinfill_special_order` on `concentric-infill`, `monotonic-infill` and `monotonicline-infill`. All three are already order-locked without reversal, so the flag would change nothing there; declaring it would be declaration-only (Rule 1).

## Depends on

- `orca-feature-gaps_14_top-bottom-surface-keys` (draft): the modules `concentric-infill`, `archimedean-chords-infill`, `octagram-spiral-infill` and `hilbert-curve-infill`; `slicer_core::plane_path::{fill_plane_path, PlanePathParams, PlanePathOutput}`; and `slicer_core::shortest_path::chain_points(&[Point2], Option<Point2>)` (created by packet 14 or packet 64, whichever lands first). Steps 3–6 wait for packet 14 to be `implemented`.
- `orca-feature-gaps_12_infill-pattern-holder-mapping` (draft): its `monotonic-infill` is a further `solid_infill` lock producer that Step 2 covers. No code dependency.
- `orca-feature-gaps_64_narrow-internal-solid-concentric` (draft): `slicer_sdk::concentric_internal::fill_concentric_internal` is a fourth multi-path `solid_infill` lock producer, emitting one tag per narrow ExPolygon (its AC-4). No code dependency. Steps 1–2 must land before packet 64 verifies its locked emission end to end.
- Steps 1–2 (the SDK and host) depend on nothing and **should land first**, before packets 12, 14 and 64 verify their locked emission end to end (packet 14's AC-14, packet 64's AC-4).

## Design notes

### Keys

| Key | Type / default | Owner(s) | Decision point | Canonical consumer |
|---|---|---|---|---|
| `top_surface_fill_order` | `enum`, values `default` / `outward` / `inward`, default `default` | `concentric-infill`, `archimedean-chords-infill`, `octagram-spiral-infill` | Print order of exposed-top paths, and whether they form one locked block | `group_fills` (center-based pattern gate, `erTopSolidInfill`); `FillPlanePath::_fill_surface_single`; `FillConcentric::_fill_surface_single`; `Fill::fill_surface_extrusion` `keep_fill_order` |
| `bottom_surface_fill_order` | same | same | Same, for exposed-bottom paths (`erBottomSurface`) | same |
| `calib_flowrate_topinfill_special_order` | `bool`, default `false`, `denied_scopes = ["tool"]` (canonical `PrintObjectConfig`, object-level only) | `archimedean-chords-infill`, `octagram-spiral-infill`, `hilbert-curve-infill` | Exposed-top paths form one locked block in `chain_polylines` order; Archimedean prints its longest fragment last, inside out | `FillPlanePath::_fill_surface_single` `is_flow_calib`; `Fill::fill_surface_extrusion` `is_flow_calib` |

Rule 3 (dead-in-canonical) was checked at oracle HEAD `3e1daccd`: all three keys are read inside `src/libslic3r/Fill/`. None has an `ORCA_CONFIG_PADDING` row or belongs in `ORCA_CONFIG_REJECTED_KEYS`. Note on `docs/ORCA_CONFIG_REFERENCE.md`: that snapshot was generated on `2026-05-19` and predates `top_surface_fill_order` / `bottom_surface_fill_order` (added upstream `2026-07-14`, present at oracle `3e1daccd` and in installed OrcaSlicer `02.08.01.55`; `calib_flowrate_topinfill_special_order` is already in the snapshot). Do **not** add either live key to `ORCA_CONFIG_REJECTED_KEYS`; refreshing `docs/ORCA_CONFIG_REFERENCE.md` is out of scope, so the CONFIG_BLOCK accepted-pair metric undercounts those two keys by 2 until the snapshot is refreshed.

**Rule 4 / ADR-0076 do not fire.** None of the three keys selects an alternative fill algorithm. Each is an ordering mode applied inside whichever holder already holds the claim: `top_surface_fill_order` and `bottom_surface_fill_order` reorder the paths of the holder that produced the exposed surface, and `calib_flowrate_topinfill_special_order` freezes and orders that same holder's top output. The pattern axes (`top_surface_pattern`, `bottom_surface_pattern`, `internal_solid_infill_pattern`) stay undeclared and holder-only exactly as ADR-0076 requires; this packet adds no selector, no `*_fill_holder` key and no value-keyed claim.

**`"1"` bool ingestion, verified in the tree.** `ConfigIngestor` (`crates/slicer-config/src/ingestion.rs`) coerces a `bool` declaration in `coerce_value`:

- `ConfigValue::Int(0|1)`;
- `ConfigValue::String` through `parse_bool`, which accepts `"1"`, `"0"` and case-insensitive `"true"` / `"false"`;
- anything else is `ConfigIngestionError::TypeMismatch`.

An Orca flow-calibration object therefore arrives as `Bool(true)`. AC-9 pins this at `ConfigScope::Object`.

**Role scoping.** Canonical sets `fill_order` only when the surface's pattern is center-based and its role is `erTopSolidInfill` (top key) or `erBottomSurface` (bottom key). Internal-solid surfaces of the same modules stay `Default`. The calibration special order requires `fill_order == Default` and role `erTopSolidInfill`. The port reads each key only for the matching exposed role:

- the top key and the calibration flag when `top_shell_index == Some(0)`;
- the bottom key when `bottom_shell_index == Some(0)`.

### Order-lock conformance (Steps 1–2)

- **`remap_order_locks_to_global(paths, next_global)`**, signature unchanged:
  - Walk the slice keeping a map `local → global`.
  - When a run of a local tag `t` starts, `t` gets `GLOBAL_BIT | next_global` and `next_global` advances by one. Every path of the run gets the same global tag.
  - If `t` starts a new run after an earlier run of `t` has ended, return `Err("order-lock local tag {t} is not contiguous")`, because ADR-0062 blocks are contiguous.
  - Unchanged:
    - tag `0` returns `Err("order-lock tag 0 is invalid")`;
    - a global tag `≥ GLOBAL_BIT | next_global` returns `Err("unknown global tag …")`;
    - other global tags pass untouched.
  - The finalization call site passes one-element slices, so its behaviour does not change (ticketed above).
- **`remap_infill_order_locks_from(ir, next)`** calls the remap once per region per vector, in the fixed order `sparse_infill`, `solid_infill`, `ironing`, `internal_bridge_infill`. This is the order `assemble_ordered_entities_with_support_identities` already walks (`crates/slicer-runtime/src/layer_executor.rs`), and it fixes the global numbering deterministically.
- **`next_global_infill_tag(ir)`** takes the maximum global tag over all four vectors of all regions. The two functions change in the same step; otherwise a later commit would reissue a tag already present in `solid_infill`.
- **`validate_infill_order_locks(previous, replacement)`**, for each of the four vectors of every previous region:
  - a block is a maximal run of paths with equal `Some(tag)`;
  - the region (matched on `object_id`, `region_id` and `variant_chain`, as today) must contain, in the same vector, a contiguous run with identical points whose paths all carry one common tag: either the original global tag, or a single local tag that the following remap maps to one global;
  - a dropped region holding any locked path in any vector is an error.

  Errors keep today's shape (`LayerStageError::OrderLockViolation { message }`, naming the tag).
- **Per-call scope of the remap.** `remap_order_locks_to_global` maps within one call, and its callers pass one vector of one region at a time (`remap_infill_order_locks_from` threads `next` across those calls). The map is therefore rebuilt per vector, never shared across vectors. That is the correct scope: a tag identifies a block inside one `InfillRegion` vector only, and a block cannot span two vectors — ADR-0062 scopes blocks to `(layer, object, region)`. No producer shares one local tag across two vectors today (re-derive with the `rg` in `implementation-plan.md` § Ordering and shared rules). If one ever did, the two runs would receive two distinct globals, which is right, because they are two unrelated blocks. AC-2's collision control pins the case that matters: two commits each tagging local `1` in the same vector of the same region get distinct globals, because `next_global` is threaded across commits.
- **Per-ExPolygon tags.** A producer may tag one ExPolygon rather than one path, and packet 64's `slicer_sdk::concentric_internal::fill_concentric_internal` does exactly that: every path of one narrow ExPolygon shares one tag. The per-tag map keeps such a run together, so it crosses the boundary as one global-tagged block; a per-path map would split it into one block per path. Validation accepts it as one equal-tag run.
- **Fixture correction.** The two executor tests named in Why pin per-path tags. Correct them to the ADR-conformant values in Step 1. Replace the non-contiguous `[1, 2, 1]` fixture with `[1, 1, 2]`, and hand-derive the expected globals in the test comment.

### Fill order in the modules (Steps 3–5)

- **`slicer_core::surface_fill_order::SurfaceFillOrder { Default, Outward, Inward }`** (ungated), with `#[derive(Default)]` (`Default`), and `pub fn from_key(value: &str) -> Option<Self>` over the three manifest strings. A `None` at `from_config` time is a fatal `ModuleError` whose message names the key and the offending value; it is never coerced to `Default`. The resolver cannot supply that check: `validate_extension` (`crates/slicer-config/src/resolution.rs`) accepts any `String` for an `enum` declaration and never compares it against the registry's `values`.
- **`concentric-infill`** (`FillConcentric::_fill_surface_single`, Arachne branch). For a non-`Default` order:
  - sort the Arachne lines by `inset_idx`, descending for `Outward` (innermost first) and ascending for `Inward`, **before** `to_thick_polyline` and the start-point chaining;
  - then run the same `start_at_index` / `clip_end` loop;
  - skip the final `reorder_by_shortest_traverse`.

  The sort is `stable_sort` over a `slicer_ir::VariableWidthLines` (`Vec<ExtrusionLine>`), which is where `inset_idx: u32` lives (0 = outermost). It is factored into one function beside `run_infill` so AC-5 can observe the index directly:

  ```rust
  pub fn order_lines_by_inset(lines: &mut VariableWidthLines, order: SurfaceFillOrder)
  ```

  `ExtrusionPath3D` carries no `inset_idx` — its fields are `points`, `role`, `speed_factor`, `tool_index` and `order_lock` (`crates/slicer-ir/src/slice_ir.rs`) — and `thick_polyline_to_extrusion_paths_2` may emit more than one path per line, so the index is not recoverable from the committed IR. `run_infill` calls `order_lines_by_inset` once per expolygon and then converts the already-ordered lines, so the emitted path sequence follows the line order.

  The block stays one tag per expolygon, as in packet 14.
- **Plane path.** `PlanePathParams` gains `fill_order: SurfaceFillOrder` and `flow_calib_special_order: bool`. `PlanePathOutput` gains `source: Vec<Point2>` (the converted, unclipped generated polyline) and `single_block: bool`. Inside `fill_plane_path`, after the clip and before the back-transform, so all points are in the shifted frame, with `shift` at the origin:
  1. If `flow_calib_special_order && fill_order == Default && kind == ArchimedeanChords`:
     - take the fragment of maximal length, choosing the first of equal maxima, as `std::max_element` does;
     - reverse it if its first point's squared norm exceeds its last point's;
     - `chain_polylines` the rest, with no `start_near`;
     - append the spiral last;
     - set `single_block = true`.
  2. Else, if `fill_order != Default`:
     - `restore_source_path_order(source, fragments)`;
     - for `Inward`, reverse the sequence and every fragment;
     - set `single_block = true`.
  3. Else, if `flow_calib_special_order` (Hilbert, Octagram): `chain_polylines(fragments)`, and set `single_block = true`. This is canonical's plain chained order, which the pattern-agnostic `fill_surface_extrusion` lock then freezes.
  4. Else: packet 14's `Default` path. Fragments come out in clip order and `single_block = false`.

  The modules emit one tag per expolygon when `single_block` is set, and one per fragment otherwise. The modules pass `fill_order` only for the matching exposed role, and `flow_calib_special_order` only for the exposed top. `fill_order` is not passed to `hilbert-curve-infill`, which canonical never gates on.
- **`restore_source_path_order`** is a verbatim port. For each fragment it finds:
  - the first and last vertices present in `source` (exact point match);
  - when none is present, the source segment nearest the fragment's first point, by squared distance.

  `slicer_core::polygon_ops::Line` holds only `start` and `end` (both `Point2`) and has no distance method, so the second lookup uses the existing ungated helper `slicer_core::geometry::point_to_segment_distance_squared(p: Point2, a: Point2, b: Point2) -> f64` (`crates/slicer-core/src/geometry.rs`), which clamps the projection to the segment and returns the squared distance. No new distance helper is needed; do not add one to `Line`.

  It reverses fragments that run against the source (`front > back`, or a dot product against the source direction `< 0` when `front == back`). It sorts by the key `(front, (first − src[front])·(src[front+1] − src[front]))`. Exact matching relies on packet 14's guarantee that `clip_polylines` copies unclipped vertices verbatim, in port units.

### ADR-0063 obligations

- **Self-clipping.** Locked top and bottom blocks lie inside the role polygon they were given, which packet 14 already asserts per module. This packet re-asserts it for the reordered blocks (AC-6, AC-7), because reversing a fragment must not move it.
- **Carve.** The linker differences untagged fill of the same region by the locked footprint. Exposed top and sparse occupy disjoint partition polygons, and the footprint is the same set of paths in a different order. At the IR boundary, after `InfillPostProcess`, the multiset of `SparseInfill` paths — points and per-point widths, order-insensitive — must therefore be identical between `default` and `inward` (AC-11). A geometry difference means the carve changed: stop and report it. An order-only difference is expected: `PathOptimizationDefault::role_group` maps `TopSolidInfill` and `SparseInfill` to the same group 4, and `group_then_nearest_neighbor` runs one greedy permutation over that group's candidates, so a changed top candidate order can reorder sparse paths without changing a single point.

### Recorded divergence (Rule 4, better than canonical)

`group_fills` declares `SurfaceFillParams params` once, outside the surface loop, and assigns `params.fill_order` only inside the center-based branch, never resetting it. A surface processed after a forced-order top or bottom surface in the same layer can therefore inherit the stale order. The effects:

- the order applies to an internal-solid center-based surface;
- through `keep_fill_order`, `Fill::fill_surface_extrusion` locks any later surface of any pattern.

The port applies each key only to its own exposed role, which is canonical's stated intent ("forced fill order applies only to top/bottom surfaces filled with a center-based pattern"). Rule 8 case 5 records whether the installed binary shows the leak.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`). The calibration squared-norm test runs in packet 14's shifted plane-path frame, not the world frame.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: orca-delegation -->
## OrcaSlicer references

Read `OrcaSlicerDocumented/` through a subagent. Cite by function name, never line number. The oracle is `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`src/libslic3r/` only; never the `Orca(pnp_gui)` fork). Findings below were verified at oracle HEAD `3e1daccd`.

- `Fill/Fill.cpp` `group_fills`: the center-based pattern gate (`ipConcentric`, `ipSpiralInset`, `ipArchimedeanChords`, `ipOctagramSpiral`) and the per-role key; the un-reset `params` (the divergence). `Layer::make_fills`: `params.fill_order` passed through.
- `Fill/FillBase.cpp` `Fill::fill_surface_extrusion`: `is_flow_calib` for any `erTopSolidInfill`, `keep_fill_order`, `no_sort = true`, `set_reverse()` on every entity.
- `Fill/FillPlanePath.cpp` `FillPlanePath::_fill_surface_single`: the `is_flow_calib` branch (`dynamic_cast<FillArchimedeanChords*>`, `std::max_element` on `Polyline::length`, the `squaredNorm` reversal, `chain_polylines`, `push_back`), the forced-order branch (`restore_source_path_order`, then a reversal for `Inward`), and `chain_polylines` for `Default`.
- `Fill/FillConcentric.cpp` `FillConcentric::_fill_surface_single` (Arachne overload): `stable_sort` by `inset_idx`, and `reorder_by_shortest_traverse` skipped under a forced order.
- `ClipperUtils.cpp` `restore_source_path_order`. `ShortestPath.cpp` `chain_polylines`, `chain_segments_greedy2`, `improve_ordering_by_two_exchanges_with_segment_flipping`.
- `PrintConfig.cpp` `PrintConfigDef::init_fff_params`: `top_surface_fill_order` / `bottom_surface_fill_order` (`coEnum`, `SurfaceFillOrder`, default `Default`); `calib_flowrate_topinfill_special_order` (`PrintObjectConfig`, `coBool`, default `false`).

### Rule 8 plan (closure, at `/swarm` time)

Run a live differential against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` (measured `02.08.01.55` in `OrcaSlicer.dll`, which carries all three key strings, so the live differential is mandatory; record the version at run time). Use presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`, script at `docs/specs/_OLD/perf-vs-orca/evidence/orca-rig-repair/prepare_orca_vendor.ps1`). The models are synthetic:

- the 20 × 20 × 4 mm cube with a 6 × 6 mm through-hole, whose hole splits the spiral into several fragments;
- a two-object plate for the per-object flag.

| # | Orca CLI | PnP CLI | Compare |
|---|---|---|---|
| 1 | `--top_surface_pattern P --top_surface_fill_order outward`, then `inward`, for P ∈ {concentric, archimedeanchords, octagramspiral} | `--top_fill_holder M --top_surface_fill_order …` | Top-surface path sequence and direction in G-code, first and last fragment |
| 2 | case 1 with `--bottom_surface_pattern P --bottom_surface_fill_order …` | same | Bottom-surface sequence; top unaffected |
| 3 | `--top_surface_pattern archimedeanchords --calib_flowrate_topinfill_special_order 1` | `--top_fill_holder archimedean-chords-infill --calib_flowrate_topinfill_special_order 1` | The longest fragment is last and runs inside out; the remainder's order |
| 4 | case 3 with `hilbertcurve`, `octagramspiral`; and with `--top_surface_fill_order inward` | same | Lock without special order; forced order wins over calib |
| 5 | top concentric `outward` plus an internal-solid concentric surface on the same layer | `--top_fill_holder concentric-infill --internal_solid_fill_holder concentric-infill --top_surface_fill_order outward` | Internal-solid order (the canonical leak) |

Paste the port-vs-Orca table into the closure record. Commit no Orca output: permanent tests use hand-derived values citing the oracle function. Where the binary and the oracle source disagree, record both and file a ticket.

## Acceptance criteria

- **AC-1** `remap_order_locks_to_global`, with `next_global = 10`:
  - Local tags `[Some(7), Some(7), None, Some(9), Some(9)]` become `[G10, G10, None, G11, G11]`, where `Gn = (1 << 63) | n`, and leave `next_global == 12`.
  - `[Some(1), Some(2), Some(1)]` returns `Err` naming tag 1 as not contiguous.
  - `[Some(0)]` returns `Err("order-lock tag 0 is invalid")`.
  - `[Some(G12)]` with `next_global = 12` returns `Err` containing `"unknown global"`.
  - `[Some(G3), Some(G3)]` passes unchanged.
  - One local-tagged run of three paths leaves three paths sharing one global tag and advances `next_global` once, not three times.

  `cargo test -p slicer-sdk --lib order_lock 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-2** Host remap over every vector.
  - A `LayerStageCommit::Infill` whose one region carries local locks of `sparse [1]`, `solid [3, 3, None, 4]`, `ironing [5]` and `internal_bridge [6, 6]` commits as:
    - `sparse [G0]`;
    - `solid [G1, G1, None, G2]`;
    - `ironing [G3]`;
    - `internal_bridge [G4, G4]`.

    That is the walk order sparse → solid → ironing → internal bridge, hand-derived in the comment. The commit payload is an `InfillIR` — `LayerStageCommit::Infill(InfillIR)` — and `InfillRegion` is one element of its `regions`; the test builds `InfillIR { regions: vec![InfillRegion { .., ..Default::default() }], ..Default::default() }`.
  - A second `Infill` commit to the same arena, carrying `solid [1, 1]` for the same region, gets `[G5, G5]`: `next_global_infill_tag` saw `G4` in `internal_bridge_infill`.
  - Collision control: two `Infill` commits, each tagging local `1` on a `solid_infill` block of the same region, leave two distinct global tags. Before this packet both stayed local `1`.

  `cargo test -p slicer-runtime --test executor order_lock 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-3** Host validation over every vector. For a committed two-path locked block in each of `solid_infill`, `ironing` and `internal_bridge_infill` in turn, an `InfillPostProcess` replacement is rejected with `LayerStageError::OrderLockViolation`, leaving the arena's infill unchanged, when it:
  - drops the block;
  - **reverses its two paths** — the same two points and the same common tag, in the other order;
  - alters a point width;
  - gives its two paths different tags.

  The reversal is the illegal mutation: ADR-0062 § Decision keeps a block "adjacent, in authored order and point direction". **Reordering is not in this list** — the same ADR lets "the block … move as a unit relative to unrelated entities", so a whole-block move is legal. A positive case runs in the same test: a replacement that moves the whole block past a neighbour — still contiguous, points and directions identical, one common tag — is accepted, is remapped, and the arena holds the block at its new position. A replacement that leaves the block where it is, contiguous, with identical points and one common tag (the global, or one fresh local), is likewise accepted and remapped. The `internal_bridge_infill` cases stage the vector in an `InfillRegion` literal: no WIT producer and no `prior-infill-region` field exposes that vector, so these cases exercise the host remap and validation arms directly. The corrected `order_lock_infill_postprocess_preserves_block` asserts both paths of the local-7 block share `G0`. `cargo test -p slicer-runtime --test executor order_lock 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-4** Kernels, values hand-derived in the test comments:
  - `restore_source_path_order` with source `(0,0) → (100,0) → (100,100)` (port units) and fragments supplied as:
    - `F1 = (100,80) → (100,60)`: no source vertex, nearest segment 1, runs against the source;
    - `F2 = (40,0) → (20,0)`: no source vertex, segment 0, runs against the source;
    - `F3 = (90,0) → (100,0) → (100,20)`: contains source vertex 1.

    The result is `[(20,0)→(40,0), (90,0)→(100,0)→(100,20), (100,60)→(100,80)]`, with keys `(0, 2000)`, `(1, 0)` and `(1, 6000)`.
  - `chain_polylines` on `[(20,0)→(30,0)], [(40,0)→(50,0)], [(30,0)→(40,0)], [(60,0)→(50,0)]` returns exactly one of two sequences, and the test asserts which one the port's tie-break produces, hand-derived in its comment:
    - `[(20,0)→(30,0)], [(30,0)→(40,0)], [(40,0)→(50,0)], [(50,0)→(60,0)]`; or
    - its exact reverse, `[(60,0)→(50,0)], [(50,0)→(40,0)], [(40,0)→(30,0)], [(30,0)→(20,0)]`.

    Derivation from both passes: the zero-length links `(30,0)–(30,0)`, `(40,0)–(40,0)` and `(50,0)–(50,0)` are forced by `chain_segments_greedy2`, so the chain is `(20,0)→(30,0)→(40,0)→(50,0)` with the fourth input path reversed to `(50,0)→(60,0)`; `improve_ordering_by_two_exchanges_with_segment_flipping` cannot lower a zero total connection cost, so it leaves the chain unchanged. Only the traversal direction is free, and the test pins the port's choice. The input order fails adjacency (`(30,0)` then `(40,0)` across the first two paths), and a first-point sort emits the fourth path as authored, `(60,0)→(50,0)`, leaving a 10-unit gap after `(50,0)`, so it produces neither sequence.

  `cargo test -p slicer-core --lib plane_path 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p slicer-core --lib shortest_path 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-5** `concentric-infill` on packet 14's annulus fixture, exposed top. `ExtrusionPath3D` carries no `inset_idx`, so the monotonicity clauses assert on the module's `order_lines_by_inset` seam (`VariableWidthLines`, each `ExtrusionLine` carrying `inset_idx`, 0 = outermost) before the conversion to paths; the remaining clauses assert on the emitted paths:
  - `order_lines_by_inset(lines, Outward)` leaves the `inset_idx` sequence non-increasing; `Inward` leaves it non-decreasing; `Default` leaves it untouched.
  - Under `"default"`, the emitted path order equals the `chain_points` order, and the test asserts it differs from both forced orders, so the fixture discriminates.
  - Under `"outward"` the emitted paths are grouped in line order: mapping each emitted path's first point back to the source line that produced it, the source-line index is non-decreasing. This is what ties the seam to the IR, since the index itself is gone by then.
  - All paths of the island share one tag in every mode.
  - `bottom_surface_fill_order = "outward"` changes the exposed-bottom order in the same way and leaves the top order at `default`.
  - An internal-solid polygon keeps `default` order under both keys.

  `cargo test -p concentric-infill --test concentric_infill_tdd fill_order 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-6** `archimedean-chords-infill` and `octagram-spiral-infill` on the annulus, exposed top:
  - The fixture yields at least 3 fragments; the test asserts this first.
  - With `"outward"`, the fragments appear in increasing `restore_source_path_order` key, and each runs with the source direction.
  - With `"inward"`, they appear in exactly the reversed sequence, each reversed.
  - One tag per island in both modes, versus distinct per-fragment tags under `"default"`.
  - The swept footprint lies inside the top polygon (+1 unit).
  - `bottom_surface_fill_order` acts on the exposed-bottom role only.

  `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd fill_order 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd fill_order 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-7** Calibration order.
  - On the annulus, exposed top, `calib_flowrate_topinfill_special_order = true`, `top_surface_fill_order = "default"`, `archimedean-chords-infill`:
    - the last path is the longest fragment;
    - its first point is nearer the spiral centre than its last point;
    - the preceding paths are exactly the sequence written in the test comment, hand-derived from the fixture's fragment endpoints by `chain_polylines`'s zero-length-link greed (the derivation in AC-4 is the template). The comment names the concrete order; the assertion compares against it, and must **not** compare against a call to `chain_polylines`, which would be a self-referential oracle (`docs/22_test_quality.md`);
    - all paths share one tag;
    - the swept footprint is contained.
  - With `top_surface_fill_order = "inward"` as well, the output equals the inward-only output, so the forced order wins.
  - With the flag on and the role exposed bottom, the output equals the flag-off output.
  - `hilbert-curve-infill` and `octagram-spiral-infill` with the flag emit `chain_polylines` order under one tag, versus per-fragment tags with the flag off.

  `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd calib 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd calib 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd calib 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-8** Registry.
  - In the real registry (`assemble_registry(real manifests, HostChannels::from_live())` succeeds):
    - both fill-order keys have `field_type == "enum"`, values exactly `["default", "outward", "inward"]` and default `"default"`;
    - `calib_flowrate_topinfill_special_order` is `bool` with default `false`;
    - the three modules' declarations reconcile, so neither `RegistryLoadError::TypeDisagreement` (a wire-type mismatch) nor `RegistryLoadError::EnumDomainDisagreement` (a different `values` array) fires.
  - Neither fill-order key is declared by `rectilinear-infill`, `gyroid-infill`, `monotonic-infill`, `monotonicline-infill` or `alignedrectilinear-infill`.

  `cargo test -p slicer-config --test surface_fill_order_keys_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-9** `"1"` ingestion, per object. `ConfigIngestor` with `calib_flowrate_topinfill_special_order = ConfigValue::String("1")` authored at `ConfigScope::Object` for object A resolves, after `resolve_scope_stack`, to `Bool(true)` for A and `Bool(false)` for object B. `"0"` resolves to `Bool(false)`. `"yes"` fails with `ConfigIngestionError::TypeMismatch` naming the key. Authoring the key at `ConfigScope::Tool(0)` with `tool_index = Some(0)` in `ResolutionTarget` fails with `ResolutionError::ScopeDenied` (`crates/slicer-config/src/resolution.rs`). `cargo test -p slicer-config --test surface_fill_order_keys_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-10** Through dispatch. Packet 14's integrated parity test gains `inward` and calibration cases for `archimedean-chords-infill` and `concentric-infill`. Native and WASM agree on the lock partition and on the order within each group. `cargo test -p slicer-runtime --test contract integrated_parity_surface_fillers 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-11** Two boundaries, same annulus cube, `top_fill_holder = "archimedean-chords-infill"`, comparing `top_surface_fill_order = "inward"` against `"default"`:
  - G-code: the decoded `;TYPE:Top surface` extrusions on the top layer appear in the module's emitted order, with no fragment reversed, so they survived the linker and `path-optimization-default`.
  - IR: in `crates/slicer-runtime/tests/executor/surface_filler_carve_tdd.rs`, after dispatching the real module at `Layer::Infill` and the real `infill-linker` at `Layer::InfillPostProcess` over one arena per run, the committed `InfillIR`'s `SparseInfill` multiset is identical between the two runs: each path's `points` (port units) and per-point `width`, compared order-insensitively by sorting serialized paths. Before the comparison the test asserts `!sparse_default.is_empty() && !sparse_inward.is_empty()` and `sparse_default.len() == sparse_inward.len()`: an empty or truncated vector would otherwise make two multisets vacuously "identical" and green a carve that produced nothing. A geometric difference means the carve changed; an order-only difference is the group-4 coupling (`PathOptimizationDefault::role_group` puts `TopSolidInfill` and `SparseInfill` in group 4) and is expected.

  `cargo test -p slicer-runtime --test e2e surface_filler_holders 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p slicer-runtime --test executor surface_filler_carve 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N1** Out-of-domain enum values fail at module construction. `validate_extension` (`crates/slicer-config/src/resolution.rs`) accepts any `String` for an `enum` declaration and never compares it against the registry's `values`, so the resolver passes `"centre-out"` through and the module is the rejection point.
  - `SurfaceFillOrder::from_key("centre-out")` and `SurfaceFillOrder::from_key("")` return `None`; `from_key("inward")` returns `Some(Inward)`.
  - Each of `concentric-infill`, `archimedean-chords-infill` and `octagram-spiral-infill` fails `from_config` on a `ConfigView` holding `top_surface_fill_order = ConfigValue::String("centre-out")` with a fatal `ModuleError` whose message contains `top_surface_fill_order` and `centre-out`; the same holds for `bottom_surface_fill_order = ConfigValue::String("")`. No path substitutes `SurfaceFillOrder::Default`.

  `cargo test -p slicer-core --lib surface_fill_order 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, `cargo test -p concentric-infill --test concentric_infill_tdd from_config 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`, `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd from_config 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'` and `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd from_config 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N2** Default identity. With none of the three keys authored, no path from `concentric-infill` or the plane-path modules changes against packet 14's outputs: the existing cases in the four module test binaries keep their assertions unchanged and stay green. A case may be added beside them; an existing case's assertion may not be deleted, loosened or rewritten to accommodate this packet. The four commands are Step 5's, repeated here as the evidence:
  - `cargo test -p concentric-infill --test concentric_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p archimedean-chords-infill --test archimedean_chords_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p octagram-spiral-infill --test octagram_spiral_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
  - `cargo test -p hilbert-curve-infill --test hilbert_curve_infill_tdd 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

  The e2e CONFIG_BLOCK canary passes. `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`
- **AC-N3** Contract errors on the new vectors. A `Layer::Infill` commit with `solid_infill` tags `[Some(0)]` fails with `OrderLockViolation` containing `"order-lock tag 0 is invalid"`, and `ironing` tags `[Some(2), None, Some(2)]` fail as not contiguous. In both cases the arena is unchanged. `cargo test -p slicer-runtime --test executor order_lock 2>&1 | tee target/test-output.log | rg 'test result: ok\. [1-9]'`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`, `cargo xtask check-literals`, `cargo xtask check-test-quality --report`
- `cargo xtask build-guests; cargo xtask build-guests --check; echo "exit=$?"` (expect `0`)
- `cargo xtask gen-config-docs --check` after regeneration
- `cargo test -p path-optimization-default 2>&1 | tee target/test-output.log` (`locked_block_*` stay green)
- `cargo test -p wave-overhangs 2>&1 | tee target/test-output.log` (its locked blocks now remap)
- the AC commands above (each already ends with the `rg 'test result: ok\. [1-9]'` guard)

## Docs impact

- `docs/02_ir_schemas.md`, the `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` paragraph ("local tags … are remapped …"): state the per-tag mapping, the contiguity error, that the host remaps and validates all four `InfillRegion` vectors, and the finalization-boundary caveat: `FinalizationOutputBuilder::apply_to` still remaps one entity at a time, so a multi-path block minted there is split per path (ticket 263). The version is unchanged, because no field is added. Check: `rg -q 'internal_bridge_infill.*order_lock|order_lock.*internal_bridge_infill' docs/02_ir_schemas.md` and `rg -q 'FinalizationOutputBuilder' docs/02_ir_schemas.md`
- `docs/adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md` § Consequences: a conformance note, not an amendment. Remap is per local tag and validation is per equal-tag run, over all four infill vectors. The finalization boundary is [ticket 263](../../specs/orca-feature-gap/issues/263-finalization-boundary-splits-order-lock-blocks.md). Check: `rg -q 'per local tag' docs/adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md`
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`; never hand-edit.

## Open questions

- `[FWD]` Packet 63 (`orca-feature-gaps_63_infill-gap-fill`) AC-6 says `validate_infill_order_locks` inspects `sparse_infill`. After Step 2, it inspects all four vectors with equal-tag blocks. Packet 63 re-emits locked paths unchanged, so it stays compliant. Its implementer re-reads this note, and nothing in packet 63's spec is amended.
- `[FWD]` Packet 14 (`orca-feature-gaps_14_top-bottom-surface-keys`) AC-14 asserts that `;TYPE:Sparse infill` blocks are byte-identical between two runs. That claim has the same defect AC-11 had: `PathOptimizationDefault::role_group` puts `TopSolidInfill` and `SparseInfill` in group 4, so two runs with different top candidate sets can reorder sparse paths without changing their geometry. The clause must move to the IR boundary the same way. Nothing in packet 14 is amended here.
- Deferred, each with an open ticket: Spiral Inset (which also carries its fill order) — [ticket 258](../../specs/orca-feature-gap/issues/258-spiral-inset-surface-holder.md); the calibration lock for linker-linked top fills — [ticket 262](../../specs/orca-feature-gap/issues/262-calibration-lock-on-linker-linked-top-fills.md); the finalization-boundary per-entity remap — [ticket 263](../../specs/orca-feature-gap/issues/263-finalization-boundary-splits-order-lock-blocks.md).

## Closure record

Branch: `pkt/21-next`. All edits were made only in
`D:\slicerProject\pinch_n_print_cli_6`.

### Rule 8 live differential

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header
`; generated by OrcaSlicer 2.5.1 on 2026-12-28`. Presets: `target/orca-vendor`
(vendor `02.08.00.16` via `prepare_orca_vendor.ps1 -RepoRoot ...`,
matching the installed `BBL.opc` stamp), `BBL/machine/Bambu Lab X1 Carbon 0.4
nozzle.json`, `BBL/process/0.20mm Standard @BBL X1C.json`,
`BBL/filament/Bambu PLA Basic @BBL X1C.json`.

Synthetic models and raw outputs stayed under
`target/scratch/orca-diff-21/` (not committed): `annulus_20x20_hole6.stl`
(20 x 20 x 4 mm cube with 6 x 6 mm through-hole), `stair_step.stl` /
`stair_mirror.stl` (a connected stepped prism with a 5.4 mm exposed-top half
and a 6.0 mm tall internal-solid half sharing layer z=4.4), and
`two_object_plate.stl` (two 20 x 20 x 4 cubes). Orca command form (options
are hyphenated CLI overrides; quoted paths with forward slashes):

```
"C:\Program Files\OrcaSlicer\orca-slicer.exe" --slice 0
  --load-settings "<machine>;<process>" --load-filaments "<filament>"
  --arrange 0 --layer-height=0.2 --initial-layer-print-height=0.2
  --nozzle-diameter=0.4 --line-width=0.45 --wall-loops=2 --top-shell-layers=4
  --bottom-shell-layers=4 --sparse-infill-density=20
  --enable-arc-fitting=disabled [per-case --key=value overrides]
  --logfile <run>/orca-cli.log --outputdir <run> <model.stl>
```

Port command form:

```
target\debug\pnp_cli.exe slice --model <model.stl>
  --module-dir modules/core-modules --no-default-module-paths
  --config <run>/config.json --output <run>/pnp.gcode --no-progress-events
```

Both sides used `layer_height = 0.2`, `initial_layer_print_height = 0.2`,
`nozzle_diameter = 0.4`, `line_width = 0.45`, `wall_loops = 2`,
`top_shell_layers = 4`, `bottom_shell_layers = 4`,
`sparse_infill_density = 20`; port JSON additionally carried the holder keys
and the packet keys at canonical defaults. Top/bottom path sequences were
decoded from extrusion moves with positive E grouped into continuous paths
(micro-segments separated by travel) per `; FEATURE:` (Orca) / `;TYPE:` (PnP)
block on the last layer, or on the shared top/internal-solid layer for case 5.

| # | Case | OrcaSlicer 2.5.1 (measured) | PnP port (measured) | Verdict |
|---|---|---|---|---|
| 1 | Annulus, top surface, each P in {concentric, archimedeanchords, octagramspiral}: `top_surface_fill_order` outward then inward | concentric: 28 top paths; outward first→last path lengths 2.30→27.55 (small→large), inward 76.02→2.30 (large→small). archimedean: 57 paths; inward is the exact reverse of outward with every fragment reversed; outward first start radius 3.52 → last 13.38 (center-out). octagram: 123 paths; inward exact reverse of outward; outward first radius 3.81 → last 13.39 | concentric: 20 paths; outward 1.89→70.92 (small→large), inward 31.14→0.34 (large→small). archimedean: 49 paths; inward exact reverse of outward; outward first radius 4.20 → last 12.51. octagram: 105 paths; inward exact reverse of outward; outward first radius 4.52 → last 12.32 | Forced order direction and sequence reversal match for all three patterns; path counts differ by the pre-existing boundary/Arachne delta (Orca 28/57/123 vs PnP 20/49/105) |
| 2 | Case 1 with `bottom_surface_pattern P` + `bottom_surface_fill_order` outward/inward | bottom: concentric 22 paths outward 0.15→33.47 / inward 70.02→0.15; archimedean 47 paths, inward exact reverse, outward first radius 4.27 → last 12.34; octagram 107 paths, inward exact reverse, outward first radius 4.62 → last 12.33. Top-surface paths are identical between bottom outward and bottom inward for all three P | bottom: concentric 20 paths outward 1.89→70.92 / inward 31.14→0.34; archimedean 49 paths, inward exact reverse, outward first radius 4.20 → last 12.51; octagram 105 paths, inward exact reverse, outward first radius 4.52 → last 12.32. Top-surface paths are identical between bottom outward and bottom inward for all three P | Bottom order acts on the exposed-bottom role only; top surface unaffected on both sides |
| 3 | `top_surface_pattern archimedeanchords` + `calib_flowrate_topinfill_special_order 1` | 57 top paths; last is the longest (561.29 mm = max); runs inside-out: start radius 4.90 → end radius 9.55 | 49 top paths; last is the longest (386.64 mm = max); runs inside-out: start radius 5.39 → end radius 8.89 | Longest fragment last and inside-out on both sides; remainder chained |
| 4 | Case 3 with `hilbertcurve` and `octagramspiral`; and archimedean with `calib=1` + `top_surface_fill_order inward` | hilbertcurve: 95 paths off / 95 on, order changed (on != off); octagramspiral: 123 off / 123 on, order changed. archimedean inward+calib equals inward-only (57 paths, identical sequence) | hilbertcurve: 89 off / 89 on, order changed; octagramspiral: 105 off / 105 on, order changed. archimedean inward+calib equals inward-only (49 paths, identical sequence) | Special order changes the emitted top sequence under one locked block; forced order wins over calibration on both sides |
| 5 | Stepped prism, top concentric `outward` + internal-solid concentric on the shared z=4.4 layer | Layer has 13 top paths + 11 internal-solid paths. Internal-solid lengths first→last 1.8→32.2 are identical between top default, outward, and inward on both stair orientations (top outward itself equals top default on a single square; inward reverses top) | Internal-solid role keeps default order regardless of the top key; identical across top default/outward/inward. (Absolute internal-solid loop order differs from Orca on this fixture, a pre-existing concentric/Arachne ordering difference, not top-key dependent.) | Installed 2.5.1 does **not** show the stale `params` leak on these fixtures; port's per-role scoping agrees with the observed binary behaviour while the canonical stale-params divergence stays recorded |

Recorded notes:

- All three keys were accepted by the installed binary and changed output
  where expected (`top_surface_fill_order`, `bottom_surface_fill_order`,
  `calib_flowrate_topinfill_special_order`), so the live differential covers
  the keys rather than an ignored option.
- The two-object plate was generated for the per-object flag; per-object
  scoping is verified in AC-9 (`ConfigScope::Object` ingestion/resolution,
  `ConfigScope::Tool` denied) because the CLI override path applies
  plate-wide.
- Rule 9 / Rule 8 deferral candidates (no new issue files allocated):
  (a) Spiral Inset fill order — ticket 258;
  (b) calibration lock on linker-linked top fills — ticket 262;
  (c) finalization-boundary per-entity remap — ticket 263;
  (d) the pre-existing Arachne concentric loop-count/path-count divergence
  (Orca 28 vs PnP 20 top; 22 vs 20 bottom) and the cross-expolygon concentric
  reorder — ticket 266;
  (e) Orca 2.5.1 ignored the earlier `center_of_surface_pattern` key on the
  installed binary (pre-existing packet-14 observation).

### Verification summary

All packet-targeted tests passed: AC-1 (`slicer-sdk --lib order_lock`),
AC-2/AC-3/AC-N3 (`slicer-runtime --test executor order_lock`), AC-4
(`slicer-core --lib plane_path`, `shortest_path`), AC-5 (`concentric_infill_tdd`),
AC-6/AC-7 (`archimedean_chords_infill_tdd`, `octagram_spiral_infill_tdd`,
`hilbert_curve_infill_tdd`), AC-8/AC-9 (`surface_fill_order_keys_tdd`),
AC-10 (`contract integrated_parity_surface_fillers`, including the new inward
and calibration cases), AC-11 (`e2e surface_filler_holders` and
`executor surface_filler_carve`), AC-N1 (`surface_fill_order` unit tests and
module `from_config` cases), AC-N2 (four module binaries plus the
`wedge_per_region_config_delivery_structural_canary` CONFIG_BLOCK canary),
`registry_census_tdd`, `path-optimization-default`, `wave-overhangs`, and
`layer_collection_builder`.

Required gates passed: `cargo xtask build-guests --sync-locks`,
`cargo xtask build-guests`, `cargo xtask build-guests --check` (exit 0),
`cargo xtask gen-config-docs` and `--check`, `cargo build --workspace`,
`cargo check --workspace --all-targets`, `cargo check --target
wasm32-unknown-unknown -p pnp-wasm`, `cargo clippy --workspace --all-targets --
-D warnings`, `cargo xtask check-literals`, `cargo xtask check-test-quality`,
and `cargo xtask check-fmt`.

Baseline notes observed on this worktree (not caused by this packet):
`cargo test -p slicer-runtime --test executor` reports 273 passed / 10 failed
in pre-existing cases outside this packet (the infill-linker/lightning/source-
identity fixtures missing `fill_multiline`, live-support planner fixtures, and
the cube-4-color Arachne tests); the packet's executor tests all pass. The
`slice_end_to_end` binary has the documented pre-existing MVP blocker
`wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers`; its CONFIG_BLOCK
canary passes. A stray gitignored `modules/core-modules/polyhole/polyhole.wasm`
(no same-stem manifest) was left from an earlier branch artifact and broke
`registry_census_tdd`; it was moved to `target/scratch/stray-backup/polyhole`
(not committed) so the real manifest census passes.
