---
packet: orca-feature-gaps_15_support-interface-spacing-and-loops
status: draft
---

# Support contact loops on the top interface

## Goal

Declare `support_interface_loop_pattern` on `traditional-support` and port canonical `LoopInterfaceProcessor::generate` at `n_contact_loops = 1` into an ungated `slicer_core::support_loops` kernel that the renderer calls on every top-interface island, so `support_interface_loop_pattern = true` emits a scalloped closed contact loop as `SupportInterface` and shrinks the interface scan fill away from it — canonical's "cover the top contact layer of the supports with loops".

## Why

`support_interface_loop_pattern` is canonical `coBool` default `false` (`PrintConfig.cpp`, label "Loop pattern interface", tooltip "This covers the top contact layer of the supports with loops. It is disabled by default."). Its only real reader in `libslic3r` is `Support/SupportCommon.cpp`: `loop_interface_processor.n_contact_loops = config.support_interface_loop_pattern.value ? 1 : 0;` followed by `loop_interface_processor.generate(top_contact_layer, support_params.support_material_interface_flow)` on each support layer's **top** contact. Neither tree engine reads it (`rg LoopInterfaceProcessor|n_contact_loops src/libslic3r/Support/TreeSupport.cpp src/libslic3r/Support/TreeSupport3D.cpp` → no matches), and bottom contacts never receive loops. This port declares neither the key nor any loop geometry, so a profile that asks for loops prints a plain scan-filled interface.

The 2026-11-30 draft of this packet described the feature as "exactly one closed loop per top-interface island", which is not what canonical produces, and it carried two items that do not belong to this seam: the `support_interface_spacing` default `0.4 → 0.5` correction and the `support_bottom_interface_spacing = -1` mirror. The default correction is Authoring-Rule-9 work owned by [ticket 221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md) (X8), and the `-1` mirror is already live host-side in `BOTTOM_AUTO_BASES` (`crates/slicer-config/src/lib.rs`), which rewrites a negative bottom count to the top count before any module sees it — canonical's `number_of_support_interface_bottom_layers` does the same. Both are therefore out of scope, and the draft's ACs for them are dropped rather than re-worded.

## Scope

- In:
  - `support_interface_loop_pattern` (bool, default `false`, group `Support`, display `Loop Pattern Interface`) in `modules/core-modules/traditional-support/traditional-support.toml`, read by `TraditionalSupport::from_config`. The display string is title-cased to match every sibling row in that manifest (`Support Enabled`, `Support Interface Spacing`, …); canonical's label is the sentence-case "Loop pattern interface" (`PrintConfig.cpp`) and its tooltip is carried verbatim in the manifest comment.
  - New ungated `crates/slicer-core/src/support_loops.rs` exporting `contact_loops(regions: &[ExPolygon], flow_width_mm: f32, margin_mm: f32) -> ContactLoops`, where `ContactLoops { loops: Vec<Vec<Point2>>, residual: Vec<ExPolygon> }`; the kernel ports `LoopInterfaceProcessor`'s constructor and `generate` at `n_contact_loops = 1`.
  - `TraditionalSupport::run_support`'s `SupportPlanRole::TopInterface` branch: when the key is true, replace the raw region list with `ContactLoops::residual` for the scan fill and push `ContactLoops::loops` as closed `ExtrusionRole::SupportInterface` paths through `SupportOutputBuilder::push_interface_path(path, true)` at the interface line width.
  - Test binary `crates/slicer-core/tests/support_contact_loops_tdd.rs` (with `required-features = ["host-algos"]` in `crates/slicer-core/Cargo.toml`) for the kernel, and `modules/core-modules/traditional-support/tests/support_contact_loops_tdd.rs` for the renderer wiring.
  - `docs/15_config_keys_reference.md` regeneration for the new `traditional-support` row, and `docs/03_wit_and_manifest.md` § Support-family claims note that loop geometry belongs to the renderer, not to an interface holder.
- Out:
  - `support_interface_spacing` default `0.4 → 0.5` (X8, [ticket 221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md)); this packet neither reads nor changes the spacing default.
  - `support_bottom_interface_spacing = -1` mirroring — live host-side in `BOTTOM_AUTO_BASES`; no module change.
  - Loops on bottom interfaces (canonical's `generate` is called once per support layer, on `top_contact_layer` only), loops on the tree family (neither `TreeSupport.cpp` nor `TreeSupport3D.cpp` contains `LoopInterfaceProcessor` or `n_contact_loops`), and loops for off-grid anchored entries (recorded divergence below).
  - **Override of [ticket 213](../../specs/orca-feature-gap/issues/213-reauthor-support-and-tree-brim.md)'s coordination instruction.** 213 asks this packet to coordinate with `support-generation-remediation_07_organic-tree-engine` because that packet also declares `support_interface_spacing` on the tree planner. This packet states the override explicitly: there is nothing to coordinate, because the loop pass is renderer-only geometry between the top-contact region and the interface scan fill, and neither canonical tree engine runs it. If `support-generation-remediation_07` later changes the tree planner's interface pitch, this packet's kernel is unaffected — it consumes whatever `flow_width_mm`/pitch its caller computed.
  - `support_interface_pattern` and the interface fill holders (`orca-feature-gaps_16_support-interface-fill-claim-holders`), which later move the interface fill — including this packet's loop call — into holder modules.
  - Ironing interaction: `support-surface-ironing` runs as a `Layer::SupportPostProcess` module and therefore reads the loop-trimmed fill (recorded divergence below).

## Depends on

None. The key is new, the kernel is new, and the renderer already owns the top-interface role and its interface flow width.

## Design notes

### Canonical algorithm (oracle `OrcaSlicerDocumented`, `Support/SupportCommon.cpp`)

`LoopInterfaceProcessor`'s constructor and its `generate` at `n_contact_loops = 1`, with `flow = interface_flow_src.with_height(layer->height)` and `w = flow.scaled_width()`:

1. `circle_radius = 1.5 * w`; `circle_distance = 3 * circle_radius`. The stamp is a **hexagon** of `circle_radius` with six vertices at `i * π/3` for `i = 0..6` (exclusive upper bound: `i = 0, 1, 2, 3, 4, 5`, matching canonical `i < 6`).
2. `top_contact_expolygons = offset_ex(union_ex(polygons), -0.5 * w)` — the domain is the unioned top-contact area inset by half a line width.
3. For each expolygon of that domain, `ClosestPointLookupType circle_centers_lookup(circle_distance - SCALED_EPSILON)`, `Points circle_centers` and `Point center_last` are declared **outside** the contour loop, so a hole contour continues the walk state the previous qualifying contour left behind: only the **first** qualifying contour of an expolygon (`if (circle_centers.empty())`) starts at its own first vertex, and later contours of the same expolygon place no vertex stamp at all. A contour qualifies only if `contour.split_at_first_point()` intersects `offset(union(overhang_polygons), 0.5 * w)`. The walk visits `(points[i-1], points[i])` for `i = 1 .. points.len() - 1` — the closing segment is never walked — and places **at most one centre per segment**:
   - `disc = b*b - 4*a*c > 0`: `t0 = (seg_current_pt == &p1) ? seg_current_t : 0`. If `t0 <= t1`, take **`t = t0`** — canonical assigns the current parameter, *not* the circle-entry root `t1`. Otherwise, if `t2 <= 1`, take `t = t2`. Otherwise the circle is not crossed inside this segment: clear `seg_current_pt` and move on without placing.
   - `disc <= 0` (the whole segment lies outside the circle): take `p1` itself as the centre.
   A candidate closer than `circle_distance - SCALED_EPSILON` to a centre already placed on this expolygon is rejected; canonical's `-- it; continue` re-walks the same segment with the rejected point as `center_last`, so the walk advances by a further `circle_distance` instead of losing the segment.
   The stamp count this produces is **segment-driven, not perimeter-driven**: a contour whose segments are all longer than `circle_distance` gets one stamp per walked segment (the AC-2 square gets four), and only a contour discretised finer than `circle_distance` converges on roughly one stamp per `circle_distance` of perimeter. Do not write a count assertion that assumes the second behaviour on a coarse polygon.
4. `loops0 = diff(external_loops, circles)` — the inset domain as filled contours minus every placed hexagon. Each resulting polygon becomes one **closed** polyline (`split_at_first_point`).
5. Clip the loops to `expand(overhang_polygons, scale_(SUPPORT_MATERIAL_MARGIN))` with `SUPPORT_MATERIAL_MARGIN = 1.5` mm (`#define` in `Support/SupportCommon.cpp`), then stitch fragments that share an endpoint (reversing as needed) and drop degenerate ones.
6. `top_contact_layer.set_polygons_to_extrude(diff(polygons, offset(loop_lines, circle_radius * 1.1)))` and the loops are appended as `ExtrusionRole::erSupportMaterialInterface` extrusion paths of `flow.width()`.

The observable invariant: the loop is a closed path along the inset contact boundary that dips inward by up to `circle_radius` at each stamp, roughly once per `circle_distance` of perimeter on a finely discretised contour and once per walked segment on a coarse one; the interface scan fill stops `1.1 * circle_radius` away from it.

### Port decisions

- **Kernel signature.** `slicer_core::support_loops::contact_loops(regions, flow_width_mm, margin_mm) -> ContactLoops` takes millimetres (the `slicer_core::polygon_ops` convention) and returns the loops plus the residual fill areas, so the renderer does not re-derive the trim. `margin_mm` is `1.5` from the caller, keeping `SUPPORT_MATERIAL_MARGIN` visible at the call site.
- **Overhang mask.** Canonical masks loop placement with `overhang_polygons`. That geometry is not carried on `SliceRegionView`; the port uses the same top-interface region it is already filling as the mask (canonical's contact polygons are themselves derived from the overhang set by `detect_support_contacts`, `crates/slicer-core/src/algos/overhang_annotation.rs`). This is a recorded divergence: it can admit a loop on a contact island that canonical would have skipped because the island no longer intersects the raw overhang after dilation. The `1.5` mm clip in step 5 uses the same region.
- **`circle_distance` dedupe radius.** Canonical's `ClosestPointInRadiusLookup` compares against `circle_distance - SCALED_EPSILON` (`SCALED_EPSILON = 100` nm-units in OrcaSlicer, `libslic3r.h`), rejecting strictly below `radius²`. At this tree's 100 nm unit (`UNITS_PER_MM = 10_000.0`), `SCALED_EPSILON` is exactly `1` PnP unit — and that 1-unit cushion is load-bearing, because `t2`-exit candidates lie at distance `circle_distance` in reals and integer truncation can land at `circle_distance - 1` (e.g. `(1.8, 0)` on the AC-2 square). The kernel therefore ports the cushion verbatim as `(circle_distance_units - 1)` (rejecting strictly below `(circle_distance_units - 1)²`), matching canonical's accept/reject boundary.
- **Layer parity is irrelevant here.** Loops depend on the contact island only, never on the layer index (unlike the body grid holder).
- **Off-grid entries.** The anchored-event route carries `AnchoredEntity` paths at a declared plane; adding loops there would require the kernel to run per entry and re-derive the trim per anchored collection. Out of scope: an off-grid entry keeps its plain top-interface scan fill and emits no loops even when the key is true. Recorded divergence, mirroring packet 61's identical decision for off-grid body linking.
- **Ironing order.** Canonical captures `polys_to_iron = polygons_to_extrude()` *before* the loop pass, so canonical irons the untrimmed fill. In this port `support-surface-ironing` is a separate `Layer::SupportPostProcess` module that runs after the renderer and therefore sees the trimmed fill. Recorded divergence with rationale: re-deriving the untrimmed fill inside the ironing module would duplicate this pass; the loops themselves are unaffected, and the visible difference is confined to a region the loop already covers.
- **No new IR, WIT, claim or module.** The key is a per-print boolean on the renderer's own manifest; the kernel is pure geometry in `slicer-core`.

## Acceptance criteria

- **AC-1** — `traditional-support.toml` carries `[config.schema.support_interface_loop_pattern]` with `type = "bool"`, `default = false`, `display = "Loop Pattern Interface"`, `group = "Support"`, and `TraditionalSupport::from_config` reads it with `require_bool` so a missing seed is a contract violation rather than a silent `false` (asserted by binding a `ConfigView` without the key and expecting the module's read to fail). `mkdir -p target && cargo test -p traditional-support --test support_contact_loops_tdd -- loop_pattern_key_is_declared_and_required 2>&1 | tee target/test-output.log` and `grep -q 'test result: ok' target/test-output.log`
- **AC-2** — over a 20 × 20 mm `TopInterface` region placed at `[-0.2, 19.8] × [-0.2, 19.8]` mm at `interface_width_mm = 0.4` (so `circle_radius = 0.6` mm, `circle_distance = 1.8` mm, and the `-0.5 * w` inset domain sits at `[0.0, 19.6]²` — 78.4 mm perimeter, first vertex at `(0, 0)`), `slicer_core::support_loops::contact_loops` returns exactly one closed loop whose first and last points are equal, and places **exactly four** hexagon stamps, at `(0, 0)`, `(1.8, 0)`, `(19.6, 0)` and `(19.6, 19.6)` mm (±1 unit each): the first at the contour's first vertex plus one per walked segment, because every segment of the 19.6 mm square is longer than `circle_distance` and canonical places at most one stamp per segment (Design notes step 3). The second fixture is the same `[0.0, 19.6]²` inset domain discretised into ten 1.96 mm segments per edge (39 walked segments): assert the structural bounds — strictly more stamps than the coarse 4-vertex square (`> 4`) and at most `40` (first vertex + at most one per 39 walked segments), with every pair of distinct placed centres separated by at least `circle_distance - 1` PnP unit — rather than pinning an unverified narrow band or `43` (the `78.4 / 1.8` ratio bounds only contours discretised finer than `circle_distance`, and the exact count on the 1.96 mm step is sensitive to ±1-unit truncation along the re-walk chain). Every loop vertex must also lie inside `offset(region, 1.5 mm)`. `cargo test -p slicer-core --features host-algos --test support_contact_loops_tdd -- square_region_loop_shape 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-3** — the same fixture at `support_interface_loop_pattern = true` emits strictly fewer top-interface scan-fill paths than at `false`, and no scan-fill vertex lies inside `offset(loops, 1.1 * circle_radius)`: the fill is trimmed by the loops and the two together cover the island without double extrusion. `cargo test -p traditional-support --test support_contact_loops_tdd -- loops_trim_the_interface_fill 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-4** — every loop path carries `ExtrusionRole::SupportInterface` **and** carries the top-interface flag: read `SupportOutputBuilder::interface_paths()`, assert each loop path appears there with `is_top_interface == true`, and assert no loop path lands on `SupportBaseInterface` or `SupportMaterial` (the builder's stored `(path, bool)` pair is the observable output; the call site is not). The downstream consequences are named so the assertion is not confused with them: the host emitter quotes `;TYPE:Support interface` and selects `support_interface_speed` for that role. `cargo test -p traditional-support --test support_contact_loops_tdd -- loops_are_top_interface 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N1** — an island narrower than `2 * circle_radius` (a 1.0 mm wide strip at `interface_width_mm = 0.4`) yields zero loops, no zero-length or self-intersecting path, and the plain scan fill is emitted unchanged; a hole-free island whose inset domain is empty yields zero loops and an empty residual without panicking. `cargo test -p slicer-core --features host-algos --test support_contact_loops_tdd -- narrow_island_yields_no_loop 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N2** — with `support_interface_loop_pattern` absent (default `false`) the committed `SupportIR` for a fixed support fixture is identical to the pre-packet baseline: shipping the key must not move the default output. `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N3** — with the key true, `SupportPlanRole::BottomInterface`, `SupportPlanRole::BaseInterface` and `SupportPlanRole::SupportBody` regions emit no loop path, and a `support_type = "tree(auto)"` region never reaches this renderer. `cargo test -p traditional-support --test support_contact_loops_tdd -- loops_are_top_interface_only 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo test -p slicer-core --features host-algos --test support_contact_loops_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support --test support_contact_loops_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (judge by exit code; the `slicer-core` edit changes every guest's fingerprint, so `cargo xtask build-guests` is expected once)
- Closure evidence under Authoring Rule 8: a live differential against the installed `orca-slicer.exe` on a 30 × 30 × 20 mm plate with `support_type = normal(auto)`, `support_interface_loop_pattern = true`, `support_interface_top_layers = 3`, comparing loop path count and top-interface direction on the first supported layer; command, version, model and per-case table go into the ticket's Answer.

## Docs impact

- `docs/15_config_keys_reference.md` — regenerated row for `support_interface_loop_pattern` under `traditional-support`. Check: `cargo xtask gen-config-docs --check && rg -q 'support_interface_loop_pattern' docs/15_config_keys_reference.md`
- `docs/03_wit_and_manifest.md` § Support-family claims: one sentence stating that contact loops are renderer geometry (canonical `SupportCommon.cpp`), not an interface holder, and that they apply to the top contact only. Check: `rg -q 'support_interface_loop_pattern' docs/03_wit_and_manifest.md`
- `docs/02_ir_schemas.md`: no change — the packet adds no IR field. Reason: the loops are `SupportIR` paths on an existing role.
- `docs/DEVIATION_LOG.md`: two recorded divergences (overhang mask substituted by the contact region; loops skipped on off-grid anchored entries) change no default-path output and are design decisions, not porting failures. Add one row only if the closure differential measures a difference on the on-grid default path; otherwise the rationale lives in this packet.

## Open questions

- `[FWD]` The ironing-order divergence (Design notes) is worth a one-line note in `docs/04_host_scheduler.md` when `support-surface-ironing` is next touched; it does not block this packet.
