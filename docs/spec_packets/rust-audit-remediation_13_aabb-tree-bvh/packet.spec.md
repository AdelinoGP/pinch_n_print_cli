---
packet: rust-audit-remediation_13_aabb-tree-bvh
status: implemented
---

# A real BVH behind `slicer_core::aabb_tree::AabbTree`

## Goal

Replace `AabbTree`'s per-query linear scan over every stored triangle, and its unused
`mesh` field, with a built-once bounding-volume hierarchy that returns results exactly
equal to the retained linear reference for `raycast_all_hits`,
`raycast_first_hit`, `closest_point`, `bounds` and `is_empty`, while the public API stays
exactly the shape orca-gap packet 49 grounds on and a new registered `H-MESH-BVH`
differential property pins that equality on random meshes.

## Why

`crates/slicer-core/src/aabb_tree.rs::AabbTree` is documented as an "Acceleration
structure for mesh raycasts, bounds queries, and closest-point lookups" and the module doc
still calls itself "Minimal TASK-014 mesh-query API scaffolding". It is not an
acceleration structure: `raycast_all_hits` runs `self.triangles.iter().filter_map(|t|
ray_triangle_intersection(...))` over every triangle, `closest_point` runs
`self.triangles.iter().map(...).min_by(closest_hit_cmp)` over every triangle,
`raycast_first_hit` delegates to `raycast_all_hits`, and the `mesh: IndexedTriangleSet`
field is reached only by two `let _ = &self.mesh;` statements placed to silence
`dead_code`. There is no spatial structure of any kind. Census row `LLM-02` records exactly
that, and the `docs/testing/properties.md` record that exercises the type (`H-MESH-QUERY`)
plus `crates/slicer-core/tests/aabb_tree_tdd.rs` measure it against references that never
notice the missing acceleration.

This is one slice because storage, build and traversal change together and nothing else
does: the five public methods, the three public types, the sort/dedup contract, the two
epsilon constants and `build_triangles`' skip-invalid-triples behaviour all stay as they
are. No non-test caller of `AabbTree` exists anywhere in the workspace — `rg 'AabbTree'
--type rust` resolves to `crates/slicer-core/src/aabb_tree.rs`, one `pub use` in
`crates/slicer-core/src/lib.rs`, and five test files (four in `slicer-core`, plus a
comment-only mention in `crates/slicer-sdk/tests/host_wrappers_tdd.rs`) — so "the
acceleration is invisible to callers" is checkable in-crate rather than argued.

**Three premises the census did not record, all grounded while authoring:**

1. **The exactness claim is available, so no tolerance is permitted.** Both paths evaluate
   the *same* per-triangle functions on the *same* `Triangle` values, and both order their
   output with total comparators (`total_cmp` on distance then `point_cmp`). Once the
   comparator is a total order, `sort_by` + `dedup_by` over the identical hit multiset
   yields the identical sequence regardless of visit order, so the assertion can be
   exact `PartialEq` on `Vec<RayHit>`. A relaxed comparison here would hide precisely the
   near-boundary pruning defect this packet exists to prevent.
2. **Editing `crates/slicer-core/src/aabb_tree.rs` marks every guest stale.** Guest discovery
   reads `modules/core-modules/<module>/wit-guest/Cargo.toml`
   (`xtask/src/build_guests.rs::discover_guests`), each of those guest crates depends on its
   module crate (`<module> = { path = ".." }`), and all 24 module manifests declare
   `slicer-sdk = { path = "../../../crates/slicer-sdk" }`. `slicer-sdk` in turn carries a
   path dependency on `slicer-core` in its unconditional `[dependencies]` table, re-declared
   with `features = ["host-algos"]` under
   `[target.'cfg(not(target_arch = "wasm32"))'.dependencies]`. The freshness fingerprint
   walks that closure, so every one of the 24 guests goes stale on the first edit of this
   file. The rebuild is part of this packet, not a surprise for the next one.
3. **`H-MESH` in `docs/specs/rust-audit-remediation-plan.md` §4.1 is three records, not
   one.** The tree holds `H-MESH-SLICE`, `H-MESH-QUERY` and `H-MESH-SCAD`. This packet keeps
   all three green, changes none of their generators or `generator_version` values, and adds
   the differential property as a fourth record of the same family rather than widening
   `H-MESH-QUERY`. Widening was the alternative and it is rejected on two grounds:
   `H-MESH-QUERY`'s `production_symbol` is `slicer_core::transform_point3` and its oracle is a
   coordinate sign/swap plus dimension-derived box geometry, so a random-mesh differential
   oracle would be new generator semantics under an unchanged id — exactly the case
   `generator_version` exists to announce — and that charter's `Acceptance` subsection is the
   record that the type has no non-test caller, which this packet may not quietly re-scope.

## Scope

- In: private node storage and a deterministic median-split build in
  `crates/slicer-core/src/aabb_tree.rs`; BVH traversal for `raycast_all_hits` and
  `closest_point`; removal of the `mesh` field; the retained linear reference
  `AabbTree::{raycast_all_hits_reference, closest_point_reference}`; the module doc
  rewrite; new in-file `#[cfg(test)]` unit tests (structure, pruning economy, tie-break)
  and new negative cases in `crates/slicer-core/tests/aabb_tree_tdd.rs`;
  `proptest_bvh_matches_linear_reference` in
  `crates/slicer-core/tests/property_geometry_common/mesh_bvh.rs` mounted from
  `crates/slicer-core/tests/property_geometry.rs`; the `H-MESH-BVH` record in
  `test-properties.toml` and its `## H-MESH-BVH` charter in `docs/testing/properties.md`;
  the `docs/testing/proptest-{rollout,geometry}-evidence.md` roster rows;
  `geometry_controls_bvh_query_mutations` plus
  `crates/slicer-core/tests/property_geometry_common/controls_bvh_query.rs`; and one new
  ADR recording the structure decision.
- Out:
  - Any change to the five public method signatures or the three public types. In
    particular `AabbTree::new(IndexedTriangleSet)` still takes the set by value and
    `closest_point(Point3) -> Option<ClosestPointHit>` keeps its shape: those are the two
    symbols orca-gap packet 49 cites when it decides the tree does not apply to 2D contour
    segments.
  - `raycast_first_hit` semantics. It stays `raycast_all_hits(...).into_iter().next()` and
    is **not** re-implemented as an early-exit search, because the contract is "first after
    sort and dedup".
  - The values of `RAY_EPSILON` (1e-6) and `HIT_DEDUP_EPSILON` (1e-5), and
    `build_triangles`' skip-invalid-triples behaviour (out-of-range index, trailing partial
    triple, non-finite vertex).
  - `IndexedTriangleSet` validation, `try_new`/`validate`, and the loader/ZIP bounds:
    packet `rust-audit-remediation_07_mesh-input-hardening`.
  - Any 2D or line-segment tree. The `AABBTreeLines` port implied by `DEV-131` and blocked
    on profiling evidence, ADR-0032's linear/bounding-box cross-layer lookup, and
    `slicer_core::perimeter_utils::signed_distance_to_boundary` are untouched.
  - Adopting `rstar` or any external spatial-index crate.
  - Wiring `AabbTree` into a production path. No such caller exists; creating one is a
    separate feature decision, and `docs/testing/properties.md`'s `H-MESH-QUERY` acceptance
    clause ("this charter claims a library contract rather than pipeline wiring") stays
    true.
  - A wall-clock or `criterion` performance gate. Pruning is proved by a visit count, not
    by timing, because a timing assertion is flaky on shared runners and this repo has no
    timing gate.
  - The `slicer-sdk` `MeshSource` `raycast_z_down` / `object_bounds` wrappers, which are a
    distinct surface (`docs/spec_packets/_OLD/test-quality-remediation_13_core-cross.md`)
    and keep their own tests.

## Depends on

- `rust-audit-remediation_07_mesh-input-hardening` (`draft`): implementation must wait.
  #7 introduces `slicer_ir::validation::validate_mesh` plus
  `IndexedTriangleSet::{validate, try_new}` and routes `slice_make_lines_for_indices`
  (`crates/slicer-core/src/triangle_mesh_slicer.rs`) and `split_connected_components`
  (`crates/slicer-helpers/src/split.rs`) through guarded index triples that it requires to
  "match the existing `slice_mesh_slabs` / `build_triangles` shape". This packet consumes
  that frozen precedent and no more: `build_triangles` keeps skipping out-of-range indices,
  trailing partial triples and non-finite vertices, and `H-MESH-BVH`'s generator asserts
  that exact skip set. Neither `try_new` nor `validate` exists in the tree today, and this
  packet never calls them. The wait is real for two reasons: both packets edit
  `slicer-core`'s mesh-query tests in the same files, and #7 owns the wording of the skip
  contract this packet pins, so pinning it first would freeze a shape #7 is still
  authoring.

## Design notes

### D1. Structure: deterministic median split, one flat node array

`AabbTree` gains private `nodes: Vec<BvhNode>` and `root: Option<u32>`; `BvhNode` is a
private struct holding `bounds: BoundingBox3` and an internal/leaf discriminant
(`left`/`right` child indices, or a `start`/`len` range into `triangles`). The build splits
the triangle range on the widest axis of the centroid bounds at the median, using
`total_cmp` on the centroid coordinate with `point_cmp` then the original triangle index as
tie-breaks; leaves hold at most `LEAF_MAX = 8` triangles.

- Deterministic by construction: the build reads only `total_cmp` and its own arrays, so
  the same mesh always produces identical `nodes` and `triangles` orders. No
  `partial_cmp`, no `HashMap` iteration, and no `f32` accumulation in the ordering key: the
  centroid sum is accumulated in `f64`, and the narrowed value is compared with `total_cmp`,
  so equal keys are exact-value ties resolved by `point_cmp` and then the original index.
- Bounded: node count is at most `2 * ceil(n / LEAF_MAX) - 1` and build depth is
  `ceil(log2(n / LEAF_MAX)) + 1`, so recursion is safe for any `Vec` that can be
  allocated; an iterative worklist is equally acceptable and must leave the same output.
- `LEAF_MAX = 8` is a Pinch 'n Print choice, **not** a canonical constant.
  `OrcaSlicerDocumented/` is absent from this tree and this packet makes no
  canonical-constant claim. `crates/slicer-core/src/aabb_tree.rs`'s porting header names
  `src/libslic3r/AABBTreeIndirect.hpp` as the origin, but the port's own contract — not the
  C++ file — is what the criteria below pin.

### D2. Storage and lifetimes

The dead `mesh` field is deleted and both `let _ = &self.mesh;` statements disappear with
it. `triangles: Vec<Triangle>` is retained and permuted into leaf order by the build;
`bounds: Option<BoundingBox3>` stays a cached field computed exactly as today by
`mesh_bounds` over every surviving triangle, so `bounds()` cannot drift from its documented
"component-wise min/max over surviving triangles, `None` for an empty tree". Because
`Triangle` values are moved, never re-derived, the per-triangle arithmetic is unchanged and
the exactness argument in D5 holds.

### D3. `raycast_all_hits` traversal

Descend nodes whose AABB the ray intersects, examine each leaf triangle with the existing
`ray_triangle_intersection`, then `sort_by(ray_hit_cmp)` and `dedup_by(same_hit)` exactly as
today. Three invariants are not negotiable:

- **The slab test is conservative.** Each slab bound is expanded by `RAY_EPSILON` before the
  comparison and a node is visited when its AABB *touches* the ray (inclusive bounds), so a
  ray grazing a node boundary still reaches the triangle inside that reports a hit under
  `RAY_EPSILON`. A strict test here silently drops genuine hits at node boundaries, which
  is the defect class the differential property exists to catch.
- **A zero direction component is never divided out.** The per-axis test handles
  `dir ≈ 0.0` by comparing `origin` against the expanded slab: `1.0 / 0.0` is `inf` and
  `0.0 * inf` is `NaN`, which in a naive slab test flips the visit decision.
- **A non-finite query short-circuits, in both paths, through one shared guard.** If any
  component of `origin` or `dir` is not finite, the query returns an empty vector before any
  node test; `closest_point` and `closest_point_reference` return `None` for a non-finite
  query point. This is the packet's one deliberate behaviour change and it is recorded in the
  new ADR. Today a `NaN` is rejected by accident rather than by contract: it survives the
  `det.abs() <= RAY_EPSILON` guard (`NaN <= x` is false) and dies one line later in the `u`
  range check, because `RangeInclusive::contains` is false for `NaN`; an infinite direction
  component is worse, because `inv_det` becomes `±0.0` and a triangle whose edge products stay
  finite yields `distance == 0.0`, i.e. a spurious hit sitting on the ray origin. Neither
  outcome can be carried into a slab test (where `NaN` flips the visit decision to "visit
  everything" or "visit nothing"), and keeping the two paths apart here would make the
  exactness contract in D5 conditional. One guard, both paths, equal by construction.

### D4. `closest_point` traversal

Descend children nearest-first, keyed by the squared distance from the query point to the
child's AABB (`0.0` when the point is inside), and prune a node only when that lower bound
is **strictly greater** than the current best `squared_distance`. Equality must descend:
`closest_hit_cmp` breaks distance ties on `point_cmp`, so an equally-distant candidate in a
pruned subtree could be the lexicographically smaller winner. The final
`min_by(closest_hit_cmp)` keeps its current shape over the collected candidates.

`raycast_first_hit` is untouched (it delegates), so its documented "first hit after sort and
dedup" contract survives two triangles whose hits differ by less than `HIT_DEDUP_EPSILON`.

### D5. Why the comparison is exact

Both paths call the same `ray_triangle_intersection` / `closest_point_on_triangle` on the
same triangle values, so the candidate multisets are identical whenever pruning is correct.
`ray_hit_cmp` and `closest_hit_cmp` are total orders (`total_cmp` chains ending in
`point_cmp`), so `sort_by` produces one sequence for one multiset and the stable-sort tie
policy is irrelevant; `dedup_by` then walks the same sequence. The criteria therefore assert
`==` on `Vec<RayHit>` and `Option<ClosestPointHit>` (their derived `PartialEq` compares
`f32` exactly). A tolerance, an epsilon-relaxed comparison or a count-only assertion in this
packet is a defect, not a style choice.

### D6. The retained linear reference

`crates/slicer-core/src/aabb_tree.rs` keeps the pre-acceleration bodies as

```
pub fn raycast_all_hits_reference(&self, origin: Point3, dir: Point3) -> Vec<RayHit>
pub fn closest_point_reference(&self, point: Point3) -> Option<ClosestPointHit>
```

both `#[doc(hidden)] pub`, in the shape
`slicer_core::algos::prepass_slice::min_cost_bridging_candidate_reference` already
establishes for a retained oracle. They are moved, not rewritten: the bodies are the current
`raycast_all_hits` and `closest_point` implementations plus the one shared non-finite guard
D3 requires, which is what keeps D5's equality contract unconditional. They are reached as
`AabbTree` methods rather than free functions so the reference needs no second copy of the
mesh and no `Clone` of `IndexedTriangleSet` at the call site.

- They need `///` docs: `crates/slicer-core/src/lib.rs` is `#![warn(missing_docs)]` and the
  acceptance gate runs clippy with `-D warnings`.
- They are **not** re-exported from `crates/slicer-core/src/lib.rs`'s root `pub use`.
- `raycast_all_hits` and `closest_point` must not call them. The pruning-economy test in D8
  is what makes that mechanically checkable; without it, a `raycast_all_hits` that quietly
  delegated would pass every other criterion here.

### D7. What the differential property proves, and what it deliberately does not

It proves traversal and pruning equivalence over random meshes, including the
skip-invalid-triples arms. It does **not** re-prove the per-triangle predicate, which is
shared with the reference by design. Per-triangle coverage stays where it already is:
`H-MESH-QUERY`'s analytic box bounds and entry/exit distances, and the six contract tests in
`crates/slicer-core/tests/aabb_tree_tdd.rs`. `docs/22_test_quality.md`'s
self-referential-oracle pattern is not triggered, because the accelerated traversal is the
subject and the reference is independent *of the traversal*; the checker is itself
mutant-tested by `geometry_controls_bvh_query_mutations`, and the charter states the
shared-predicate limit explicitly rather than leaving it to be discovered.

### D8. Structure and pruning are proved mechanically

Two in-file `#[cfg(test)]`-only mechanisms, neither compiled into the library:

- A leaf-partition test: for a 1,024-triangle grid mesh, `nodes.len() > 1`, every triangle
  index appears in exactly one leaf, no leaf exceeds `LEAF_MAX`, every node's `bounds`
  contains each triangle beneath it, and the root bound equals `mesh_bounds` over all
  triangles.
- A visit counter: a `#[cfg(test)] thread_local!` `Cell<usize>` incremented once per
  triangle test in **both** query paths — inside the pruned traversal of
  `raycast_all_hits` and inside the full scan of `raycast_all_hits_reference` — and reset
  with `reset_triangles_examined()` by the test before **each** query, so every count is
  measured independently. Thread-local rather than a plain static so parallel libtest
  threads cannot interfere. The test asserts that a ray hitting one triangle of the
  1,024-triangle mesh examines fewer than 64 triangles while
  `AabbTree::raycast_all_hits_reference` on the same tree examines all 1,024. The second
  half is the non-vacuity control: it proves the counter counts and the two paths really
  differ. A counter wired only into the accelerated entry point would report `0` for the
  reference and vacate that control, which is why the increment lives in both bodies rather
  than only the fast one.

### D9. ADR conformance

`rg -il 'aabb|bvh' docs/adr/` resolves to three files, each read in full while authoring:

- `docs/adr/0012-spatial-indexing-as-reconstruction-only-companions.md` — status
  `Superseded (Packet 95)`; the `PaintRegionIR` / `PaintRegionRTreeIndex` machinery it
  describes was deleted wholesale. Its rejected alternative ("a hand-rolled AABB tree ...
  rejected unless a future packet identifies a profile-driven need") concerns a **2D**
  point-in-region index over an **IR**, and its normative content (Arc companion, serde
  skip, linear fallback, index types in `slicer-core` not `slicer-ir`) is untouched here:
  `AabbTree` is a pre-existing 3D mesh-triangle type in `slicer-core`, it is not stored on
  any IR, and this packet adds no crate dependency. Dependency cost is **not** the
  discriminator: `rstar = "0.12"` is already an unconditional dependency of `slicer-core`,
  where `crates/slicer-core/src/perimeter_spatial.rs` uses it for 2D point and
  segment-edge box queries (`nearest_neighbor`, `locate_in_envelope_intersecting`). `rstar` is
  declined on query semantics instead, as the new ADR records: `AabbTree` requires
  slab-pruned 3D ray/triangle intersection for `raycast_all_hits` and a `closest_point` that
  resolves ties through `closest_hit_cmp`'s total order over `(squared_distance, point)`.
  `rstar` provides neither natively — it has no slab-pruned ray/triangle kernel, and
  `nearest_neighbor` returns its own candidate ordering rather than honouring a
  caller-supplied comparator — so adopting it would still mean hand-written traversal
  kernels, now over a heavier tree node layout than the flat `BvhNode` array D1 specifies.
- `docs/adr/0032-curled-edge-slowdown-shares-overhang-speed-table.md` — states that the
  curled-edge cross-layer lookup is "a linear/bounding-box scan, not an AABB tree". That
  decision stands: this packet does not wire `AabbTree` into `overhang_speed` or any
  cross-layer path, and the new ADR cites 0032 to say so.
- `docs/adr/0031-overhang-classification-at-prepass.md` — mentions an "AABB-prefilter" on
  facet classification, which is a 2D bounding-box filter unrelated to this type.

Three further ADRs constrain *where* the pieces live rather than what the tree does:

- `docs/adr/0004-test-support-lives-in-slicer-sdk.md` puts test-support APIs (thread-locals,
  fixtures, mock host state) in `slicer_sdk::test_support` behind the `test` feature. The
  retained reference is **not** that: it is a production algorithm kept as an oracle, carries
  no thread-local or fixture state, and its in-tree precedent is the `#[doc(hidden)] pub`
  `min_cost_bridging_candidate_reference` in `crates/slicer-core/src/algos/prepass_slice.rs`.
  ADR-0004's guest-build constraint stays satisfied: the reference adds roughly forty lines to
  `slicer-core`'s wasm32 build and enables no feature, least of all `slicer-sdk/test`.
- `docs/adr/0033-host-service-bridge-for-host-only-algorithms.md` bridges `host-algos`-gated
  algorithms across WIT. Nothing here needs a bridge: `aabb_tree` is pure `f32` arithmetic with
  no `rayon`/`boostvoronoi` edge, which is why `docs/05_module_sdk.md` lists it among the
  unconditional primitives.
- `docs/adr/0064-existing-tests-retire-if-unjustified.md` and
  `docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md` govern the tests. The six
  `crates/slicer-core/tests/aabb_tree_tdd.rs` tests and the in-file dedup test are **retained
  unmodified** because each names the regression input that would slip through without it
  (bounds extrema; entry/exit ordering; a miss that must stay a miss; the empty tree; coplanar
  dedup), and three of them already carry `KEEP-review (core-cross)` markers saying so. Every
  test this packet adds must name its own regression input and pass
  `cargo xtask check-test-quality` with no waiver.

The new ADR (`docs/adr/0079-aabb-tree-bvh-acceleration.md`) records the median-split
decision, the rejected `rstar` alternative — declined on query semantics rather than
dependency cost, since `rstar` is already an unconditional `slicer-core` dependency for 2D
boxes in `perimeter_spatial.rs` yet offers no slab-pruned ray/triangle kernel and no
nearest-neighbour ordering that honours a caller's tie-break — the exactness contract, the
shared-predicate limit, and the non-finite guard as this packet's one deliberate behaviour
change. It supersedes nothing and amends nothing.

`0079` is a **reservation, not a fact**: `ls docs/adr | tail -1` reported `0077` at
authoring, so re-derive the free number at creation time and renumber every reference in
this packet if it is taken. `0078` is deliberately skipped because the sibling packet
`rust-audit-remediation_02_live-bugs-and-soundness` already reserves
`docs/adr/0078-paint-derived-tool-tie-break.md`, and two generated packets in one program
must not claim the same draft number.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

`aabb_tree.rs` is in every guest's path-dependency closure (Why, premise 2), so the
expected sequence is exit `1` after the last `slicer-core` edit, then `cargo xtask
build-guests`, then exit `0`. No `[[test]]` table changes: this packet adds no test target,
only modules inside the existing `property_geometry` and `property_geometry_controls`
targets, and `build-guests` strips `[[test]]` from the normalized manifest fingerprint
anyway.

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

That rule stops at this file: `IndexedTriangleSet.vertices` are unscaled `f32` millimetres
and this packet introduces no unit conversion of any kind. `RayHit::distance` is the
parametric `t` along the supplied direction and the tree never normalizes, so the criteria
use unit-length axis-aligned rays whenever a millimetre claim is made.

## Acceptance criteria

- **AC-1** `AabbTree::new` builds a hierarchy over a 1,024-triangle grid mesh: more than one
  node, every triangle index in exactly one leaf, no leaf larger than `LEAF_MAX = 8`, every
  node's `bounds` containing each triangle beneath it, and the root bound equal to
  `mesh_bounds` over every surviving triangle.
  `cargo test -p slicer-core --lib aabb_tree::tests::bvh_structure_partitions_every_triangle 2>&1 | tee target/test-output.log`
- **AC-2** Pruning is real and measurable: a unit `+Z` ray that hits one triangle of that
  1,024-triangle mesh examines fewer than 64 triangles, while
  `AabbTree::raycast_all_hits_reference` on the same tree examines all 1,024. Both counts are
  taken by the same counter, reset with `reset_triangles_examined()` immediately before each
  call, so the reference half cannot report `0`.
  `cargo test -p slicer-core --lib aabb_tree::tests::raycast_examines_a_bounded_number_of_triangles 2>&1 | tee target/test-output.log`
- **AC-3** `H-MESH-BVH` executes under the registry lane and asserts exact `==` between the
  accelerated and reference results for `raycast_all_hits`, `raycast_first_hit` (against
  `raycast_all_hits_reference(...).first()`), `closest_point`, `bounds` and `is_empty` on
  every generated case, with no tolerance and no `prop_assume`; the log carries a controller
  end event with `"outcome":"passed"` and `"accepted_cases":64`, and neither
  `unregistered_property_test` nor `missing_property_execution`.
  `cargo xtask test --summary --properties --property H-MESH-BVH --tier routine 2>&1 | tee target/test-output.log`
- **AC-4** The six pre-existing tests in `crates/slicer-core/tests/aabb_tree_tdd.rs`
  (`empty_mesh_reports_no_bounds_hits_or_closest_point`,
  `bounds_match_unit_cube_vertex_extrema`,
  `positive_z_raycast_from_below_hits_cube_bottom_face_first`,
  `raycast_all_hits_returns_sorted_entry_and_exit_intersections`,
  `closest_point_projects_queries_below_and_above_the_cube`,
  `ray_miss_returns_no_intersections`) and the in-file
  `raycast_all_hits_deduplicates_coplanar_face_hits` pass **with no edit to their bodies**,
  and the methods keep their exact signatures: `new(IndexedTriangleSet)`,
  `is_empty() -> bool`, `bounds() -> Option<BoundingBox3>`,
  `raycast_first_hit(Point3, Point3) -> Option<RayHit>`,
  `raycast_all_hits(Point3, Point3) -> Vec<RayHit>`,
  `closest_point(Point3) -> Option<ClosestPointHit>`.
  `cargo test -p slicer-core --test aabb_tree_tdd 2>&1 | tee target/test-output.log`
- **AC-5** `geometry_controls_bvh_query_mutations` feeds the property's own checker five
  fabricated accelerated results — a dropped hit, an extra hit, a reordered pair, a distance
  perturbed by `1e-3`, and a `closest_point` answer picking the lexicographically larger of
  two equidistant candidates — and requires each to be rejected with its own message, while
  the real `AabbTree` passes the same checker on a named fixture.
  `cargo test -p slicer-core --features property_testing,host-algos --test property_geometry_controls -- geometry_controls_bvh_query_mutations 2>&1 | tee target/test-output.log`
- **AC-6** `test-properties.toml` carries one `[[property]]` with `id = "H-MESH-BVH"`,
  `target_name = "property_geometry"`,
  `test_name = "proptest_bvh_matches_linear_reference"`,
  `charter = "docs/testing/properties.md#h-mesh-bvh"`, and `routine` plus `extended`
  profiles carrying `max_abs_mm`, `max_triangles` and `max_queries`;
  `docs/testing/properties.md` carries the matching `## H-MESH-BVH` section with `Registry
  record`, `Stable property ID`, `Owner`, `Contract`, `Domain`, `Strategy`, `Oracle`,
  `Tolerance`, `Shrinking`, `Execution`, `Failure record` and `Acceptance` subsections.
  `rg -q 'id = "H-MESH-BVH"' test-properties.toml`
  `rg -q '^## H-MESH-BVH$' docs/testing/properties.md`
- **AC-7** The new ADR exists at the reserved `0079` (re-derived at creation time with
  `ls docs/adr | tail -1`, then every reference in this packet renumbered if taken) and
  records the median-split decision, the rejected `rstar` alternative as a **query-semantics**
  rejection — `rstar` is already an unconditional `slicer-core` dependency used by
  `perimeter_spatial.rs`, so the reason is the missing slab-pruned ray/triangle kernel and its
  inability to honour `closest_hit_cmp`'s tie-break during nearest-neighbour descent, never
  dependency cost — the exactness contract, the shared-predicate limit, and why
  `docs/adr/0012` (superseded) and `docs/adr/0032` do not block it.
  `rg -q 'raycast_all_hits_reference' docs/adr/0079-aabb-tree-bvh-acceleration.md`
  (adjust the number to the one re-derived at creation)
- **AC-8** The roster rows are updated so the documentation matches the registry:
  `docs/testing/proptest-rollout-evidence.md` lists `H-MESH-BVH` in the `H-MESH` family row
  and in its per-record table, and `docs/testing/proptest-geometry-evidence.md` lists it in
  the profiles, independent-oracle and measurement tables.
  `rg -q 'H-MESH-BVH' docs/testing/proptest-rollout-evidence.md docs/testing/proptest-geometry-evidence.md`
- **AC-9** The sibling charters are untouched and still green under their existing records:
  `H-MESH-QUERY` passes the routine tier with its `generator_version = 1` and unchanged
  bounds keys, and `crates/slicer-core/tests/property_geometry_common/mesh_query.rs` is not
  edited.
  `cargo xtask test --summary --properties --property H-MESH-QUERY --tier routine 2>&1 | tee target/test-output.log`
- **AC-N1** An empty mesh reports `is_empty() == true`, `bounds() == None`, an empty
  `raycast_all_hits`, `raycast_first_hit == None` and `closest_point == None`; a mesh whose
  every triple is out-of-range, a trailing partial triple, or a non-finite vertex yields the
  same empty tree (skip-invalid-triples unchanged, no panic); a mesh of collinear zero-area
  triangles reports no ray hits and clamps `closest_point` onto its segments.
  `cargo test -p slicer-core --test aabb_tree_tdd -- bvh_degenerate_and_invalid_inputs 2>&1 | tee target/test-output.log`
- **AC-N2** A ray lying in a triangle's plane, a ray parallel to that plane but displaced,
  and a zero-length direction all return no hit from that triangle while a second,
  non-parallel triangle in the same mesh still reports its hit; the zero direction does not
  panic and does not report a spurious hit at the origin.
  `cargo test -p slicer-core --test aabb_tree_tdd -- ray_parallel_and_zero_direction 2>&1 | tee target/test-output.log`
- **AC-N3** A `NaN` **or infinite** component in the ray origin or direction returns an empty
  hit vector, a `NaN` or infinite query point returns `None` from `closest_point`, and neither
  panics; each case is asserted on a non-empty tree and equals the matching `_reference`
  answer, so the shared guard is proved to run before any node test (without it the infinite
  arms can mint a distance-`0.0` hit at the origin, as recorded in D3).
  `cargo test -p slicer-core --test aabb_tree_tdd -- non_finite_query_inputs 2>&1 | tee target/test-output.log`
- **AC-N4** Two triangles equidistant from the probe point resolve to the lexicographically
  smaller point through `closest_hit_cmp`'s `point_cmp` tie-break even when the loser sits in
  a pruned subtree, and two coincident triangles at the same distance produce exactly one
  deduped `RayHit`.
  `cargo test -p slicer-core --lib aabb_tree::tests::closest_point_tie_break_and_dedup 2>&1 | tee target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo test -p slicer-core --test aabb_tree_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --lib aabb_tree 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-core --features property_testing,host-algos --test property_geometry_controls 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-MESH-QUERY --tier routine 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-MESH-BVH --tier routine 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-MESH-BVH --tier extended 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (expected exit `1` before the rebuild), then
  `cargo xtask build-guests`, then `cargo xtask build-guests --check` (expected exit `0`)
- Closure only, after the narrow commands are green: `cargo xtask test --summary --workspace`

## Docs impact

- `docs/adr/0079-aabb-tree-bvh-acceleration.md` (new; `0079` is the reservation, and
  `0078` belongs to `rust-audit-remediation_02_live-bugs-and-soundness`; re-derive the free
  number before creating the file):
  `rg -q 'raycast_all_hits_reference' docs/adr/0079-aabb-tree-bvh-acceleration.md`
- `docs/testing/properties.md` § `H-MESH-BVH` (new charter, placed after `H-MESH-QUERY`):
  `rg -q '^## H-MESH-BVH$' docs/testing/properties.md`
- `docs/testing/proptest-rollout-evidence.md` § family roster and § per-record table:
  `rg -q 'H-MESH-BVH' docs/testing/proptest-rollout-evidence.md`
- `docs/testing/proptest-geometry-evidence.md` § Profiles, § Independent oracles and their
  limits, § Measurements: `rg -q 'H-MESH-BVH' docs/testing/proptest-geometry-evidence.md`
- `crates/slicer-core/src/aabb_tree.rs` module doc: the "Minimal TASK-014 mesh-query API
  scaffolding" sentence goes; `rg -q 'scaffolding' crates/slicer-core/src/aabb_tree.rs` must
  stop matching.
- No change to `docs/05_module_sdk.md` (`aabb_tree` remains a pure, unconditional
  `slicer-core` module), `docs/08_coordinate_system.md`, `docs/02_ir_schemas.md` (no IR
  field), any WIT file, the scheduler, claims, or the SDK contract.
- `docs/specs/rust-audit-remediation-plan.md` is **not** edited by this packet; the `#13`
  Ledger row belongs to the closing implementer.

## Open questions

- `[FWD]` `LEAF_MAX = 8` and the median split are the authored defaults. The implementer may
  substitute a different leaf cap or a SAH split only if AC-1, AC-2 and AC-3 still pass
  unchanged, and must then record the choice and its measurement in the new ADR rather than
  leaving the code disagreeing with the document.
- `[FWD]` The visit counter is specified as a `#[cfg(test)] thread_local!` in
  `crates/slicer-core/src/aabb_tree.rs`. If a clippy or `check-test-quality` finding makes
  that shape unworkable, a `#[cfg(test)]`-gated counter field is acceptable; a
  `#[cfg(feature = "property_testing")]` instrumented production path is not, because the
  library must not carry query instrumentation.
