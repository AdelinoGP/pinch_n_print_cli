# 150 — Phase 5 width-limiting deletes slice area instead of returning it to BASE

Type: task
Status: resolved
Assignee: wayfinder session (ses_de109943effeLUfdAHMA8nF5hl) — claimed 2026-11-27, resolved 2026-11-27
Blocked by: —
Map: ../map.md

## Question

Filed by ticket 98 (2026-09-10) from the parity audit of `run_phase5_width_limit`
against canonical `cut_segmented_layers` (`MultiMaterialSegmentation.cpp`).

**The defect.** `run_phase5_width_limit`
(`crates/slicer-core/src/algos/paint_segmentation/mod.rs`) erodes each painted
region to a band of `mmu_segmented_region_max_width` measured in from the layer
outline, then writes back **only** regions with a non-empty `variant_chain`:

```rust
for region in &mut working[i].regions {
    if region.variant_chain.is_empty() { continue; }   // BASE skipped
    if let Some(polys) = layer_map.get(&region.variant_chain) {
        region.polygons = polys.clone();               // = difference_ex(polys, inner)
    }
}
```

The kernel `cut_segmented_layers`
(`crates/slicer-core/src/algos/paint_segmentation/width_limit.rs`) carries the
same skip (`if chain.is_empty() { continue; }`, commented "base region is left
unchanged"). BASE was computed earlier in the Phase 7 compose block as the
**residual** — `polys_by_color[&None]`, the unpainted Voronoi cells — so it does
not cover the painted interior. Nothing downstream re-derives it: the Phase 6
"full layer cross-section" is built as the union of all regions, which is now
holed.

Net effect: the painted area lying deeper than `max_width` inside the outline
belongs to **no region**. That contradicts this file's own stated invariant —
*"segmentation PARTITIONS area, it never removes it"* (the invariant backstop
immediately above the Phase 5 call site), which only guards the compose block,
not Phase 5.

**Canonical does not lose the area.** Canonical cuts *every* index including
`extruder_idx == 0` (the unpainted facet state), but its segmented regions are
**overrides on a parent `LayerRegion` that covers the whole slice**:
`apply_mm_segmentation` (`PrintObjectSlice.cpp`) splits the parent by the
per-extruder expolygons and whatever no extruder claims stays with the parent,
printing with the object's default filament. The port's regions are a partition,
not an override set, so the port's equivalent of "falls back to the parent" is
"BASE absorbs the remainder".

**Measured, 2026-09-10** (debug `pnp_cli`, `resources/cube_4color.3mf`,
`--module-dir modules/core-modules --no-default-module-paths`, default slice vs
`{"mmu_segmented_region_max_width": 2.0}`), extrusion length by `;TYPE:`:

| type | default | max_width=2.0 | delta |
|---|---:|---:|---:|
| Sparse infill | 838.12 | 283.47 | **−66%** |
| Internal solid infill | 217.92 | 98.81 | **−55%** |
| Inner wall | 1086.81 | 2266.58 | +109% |
| Outer wall | 1476.75 | 1980.40 | +34% |

Fill collapses (the interior is unowned) while walls more than double (every
surviving band gets its own perimeter loops). The object's volume did not
change. The two existing e2e gates
(`crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`, AC-5/AC-6)
assert only that the toolpath *differs* from the default slice, so they pass on
a slice that has lost most of its infill.

**The question to resolve:** land the parity fix and the invariant that would
have caught it. Expected shape — after the kernel returns, BASE's polygons
become `layer_total_contours − union(painted after erosion)` (BASE *grows*,
matching canonical's "interior prints with the default filament"), guarded by an
area-conservation assertion over the whole region set rather than a per-region
one. Decide en route:

- whether the BASE re-derivation belongs in the kernel or in the driver's
  write-back (the kernel currently takes `input_expolygons_per_layer` as the
  union of all regions, so it already has the layer contour);
- what happens on a layer where BASE was dropped entirely (the compose block
  drops BASE when there are neither modifier annotations nor residual cells);
- whether the modifier-annotation branch (BASE = full layer contours, so BASE
  and painted regions **overlap** by construction) needs a different rule;
- whether the area-conservation invariant is asserted in the pipeline or only in
  tests.

Sized at claim time per the map's "Packets are for complex implementation only"
rule: this is a geometry change to a parity-critical pass with an invariant to
add, so it is a packet candidate, not obviously a direct in-session fix.

### Premise update (applied by ticket 156, 2026-11-26)

Defect **still present** after the `proptest-openrscad` / `perf-vs-orca` merges
(verified in tree): `run_phase5_width_limit`
(`crates/slicer-core/src/algos/paint_segmentation/mod.rs`) writes back **painted
regions only** (`if region.variant_chain.is_empty() { continue; }`), and the
kernel `width_limit::cut_segmented_layers`
(`crates/slicer-core/src/algos/paint_segmentation/width_limit.rs`) erodes the
whole-layer union inward and subtracts that interior from each painted chain
while `continue`-ing the base chain. The eroded area therefore vanishes instead
of returning to the base partition, and a variant that empties stays empty
(D15). No return path exists anywhere in the pass.

## Answer

Resolved 2026-11-27 by direct implementation, no packet. Claim-time re-sizing
found the whole change is a repair inside the existing
`run_phase5_width_limit` / `cut_segmented_layers` decision point: no new
IR/WIT field, no new module, no new geometry generator, and no config key. The
ticket's "packet candidate" line was a sizing hint from 2026-09-10; the map's
"Packets are for complex implementation only" rule points at direct work here.

### Root cause — two coupled defects

1. **The eroded painted area was written back to the painted chain only.**
   `run_phase5_width_limit`
   (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`) updated each
   non-empty `variant_chain` and never touched its BASE region. The kernel
   `cut_segmented_layers` (`crates/slicer-core/src/algos/paint_segmentation/width_limit.rs`)
   likewise `continue`s the base chain, so the area clipped from paint belonged
   to no region.
2. **`input_expolygons_per_layer` was a flat list, not a union.** The driver
   collected every region polygon into a `Vec` and passed it to the kernel.
   Clipper2's offset on that list treats the BASE residual cells' holes as real
   holes and enlarges them, instead of eroding the filled layer cross-section.
   At `mmu_segmented_region_max_width = 2.0` on `resources/cube_4color.3mf`
   this made the pre-fix pass a **no-op** (the G-code was byte-identical to the
   default slice); at `0.5 mm` the flat-list offset does erode the painted
   cells, and the vanished area is unambiguous. The ticket's original 2.0
   measurement was taken against a different slice configuration; the defect
   class is the same and both cases are fixed here.

### Fix

- `run_phase5_width_limit` now unions each layer's region polygons before
  handing them to the kernel, so the kernel offsets the full cross-section
  (canonical `apply_mm_segmentation`'s parent region covers the whole slice).
- Before the kernel runs, the driver captures each BASE region's painted
  footprint keyed by `(object_id, base_region_id)`. Painted ids are minted as
  `base_region_id * PAINT_VARIANT_REGION_ID_STRIDE + hash`
  (`try_paint_variant_region_id`), so `phase5_base_id` recovers the owning
  base; keying by object prevents two objects that share a base id from sharing
  a footprint.
- After the kernel writes back, `painted_before − painted_after` is added to
  that BASE region (`BASE_new = BASE_old ∪ removed`). For a partition this is
  exactly the ticket's `layer_total − union(painted after erosion)`, and it
  handles multiple base regions per object without duplicating polygons. This
  is the partition equivalent of canonical's "whatever no extruder claims stays
  with the parent".
- A BASE region with non-empty modifier-volume `segment_annotations` is left
  alone: it already carries the full layer contours so annotations stay
  addressable, and growing it would double the geometry.
- A debug-only per-object area-conservation assertion now runs after the pass.
  It compares the union of all regions with the pre-Phase-5 union and fails if
  area was dropped. This is the invariant the ticket asked for; it does not run
  in release builds.

### Decisions the ticket asked for

- **Kernel or driver?** Driver. The kernel has only the layer-level union and
  no base identity or annotation routing; the driver owns the `SlicedRegion`
  set and can return each base's share.
- **A layer where BASE was dropped entirely?** The current compose block never
  drops BASE: it emits an empty BASE region when there is neither a modifier
  annotation nor a residual cell. The fix grows that empty BASE. If a future
  change removes BASE for painted layers, the debug area assertion will catch
  the resulting loss; recreating an absent BASE is deliberately not guessed
  here.
- **Modifier-annotation branch?** Skipped as described; BASE is already
  full-contour, and the painted regions are overrides, not a partition.
- **Invariant in the pipeline or tests only?** Both: a debug-only pipeline
  assertion plus the unit and e2e tests below.

### Measured evidence (2026-11-27, debug `pnp_cli`)

`resources/cube_4color.3mf`, `--module-dir modules/core-modules
--no-default-module-paths`; extrusion lengths by `;TYPE:` (prime tower excluded
from the total):

| value | Sparse infill | Internal solid | Total (no tower) |
|---|---:|---:|---:|
| default | 1568.26 | 198.07 | 4593.32 |
| width 0.5 before | 55.40 | 69.55 | 2990.00 |
| width 0.5 after | 927.23 | 164.50 | 4984.65 |
| width 2.0 before | 1568.26 (no-op) | 198.07 | 4593.32 |
| width 2.0 after | 656.11 | 168.69 | 6492.63 |

The total extrusion is above the default after the fix because the surviving
painted bands get their own perimeter loops, matching the ticket's own
wall-increase observation. The remaining sparse-infill deficit is consistent
with that extra wall area, not with unowned material: the debug assertion and
the unit test both verify area conservation.

### Tests and verification

- New unit `width_limit_returns_eroded_interior_to_base`
  (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`): a 10 mm layer
  partitioned into a BASE ring and a centered 2 mm painted square, with a 2 mm
  width limit. The painted square erodes to empty; the test asserts BASE
  returns to ~full area and the layer area is conserved. On the pre-fix code
  BASE remains the 96 mm² ring of a 100 mm² layer.
- New unit `width_limit_returns_interior_to_each_objects_base`: two objects
  sharing base id `0` must each absorb only their own eroded paint. The
  `(object_id, base_region_id)` key prevents the base-id-only alias; the test
  asserts each object's BASE stays at its own 100 mm².
- New e2e `cube_4color_phase5_width_limit_returns_interior_to_base`
  (`crates/slicer-runtime/tests/executor/cube_4color_phase5_tdd.rs`): default
  vs `mmu_segmented_region_max_width = 0.5`; asserts sparse infill ≥ 0.5×
  default, internal solid ≥ 0.75× default, and total extrusion ≥ 0.95×
  default. Pre-fix the ratios are 3.5% / 35% / 65%; post-fix they are
  59% / 83% / 108%.
- Existing AC-5/6/7 (`cube_4color_phase5_tdd.rs`) and the paint-segmentation
  integration tests stay green.

Commands run: `cargo test -p slicer-core --features host-algos --lib`
(214 passed, 3 ignored); `cargo test -p slicer-core --features host-algos
--test paint_segmentation_mmu_partition_tdd --test
paint_segmentation_base_fallback_tdd --test
paint_segmentation_multi_object_isolation_tdd` (6 passed total);
`cargo test -p slicer-runtime --test executor cube_4color_phase5` (4 passed);
`cargo test -p slicer-runtime --test executor cube_4color` (33 passed);
`cargo clippy -p slicer-core --features host-algos --all-targets -- -D
warnings`; `cargo clippy -p slicer-runtime --all-targets -- -D warnings`;
`cargo xtask check-fmt` (62 packages clean); `cargo xtask check-literals`
(0 violations); `cargo xtask check-test-quality --report` (0 findings); and
before/after real `pnp_cli` slices of `resources/cube_4color.3mf`.

No deviation row; the fix removes a behavioural divergence rather than
introducing one.
