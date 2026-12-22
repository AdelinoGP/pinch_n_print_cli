# ADR-0079 — `AabbTree` accelerates mesh queries with a deterministic median-split BVH

## Status

Accepted (2026-12-22). Implemented by
[`rust-audit-remediation_13_aabb-tree-bvh`](../spec_packets/rust-audit-remediation_13_aabb-tree-bvh/packet.spec.md),
which closes audit finding `LLM-02`. The number `0079` was re-derived at creation time
(`ls docs/adr | tail -1` reported `0078`); `0078` belongs to
`rust-audit-remediation_02_live-bugs-and-soundness`.

## Context

`crates/slicer-core/src/aabb_tree.rs::AabbTree` was documented as an "Acceleration
structure for mesh raycasts, bounds queries, and closest-point lookups" while its module
doc still called itself "Minimal TASK-014 mesh-query API scaffolding". It was not an
acceleration structure: `raycast_all_hits` ran
`self.triangles.iter().filter_map(|t| ray_triangle_intersection(...))` over every stored
triangle, `closest_point` ran `self.triangles.iter().map(...).min_by(closest_hit_cmp)`
over every triangle, `raycast_first_hit` delegated to `raycast_all_hits`, and the
`mesh: IndexedTriangleSet` field was reached only by two `let _ = &self.mesh;`
statements placed to silence `dead_code`. Census row `LLM-02`
(`docs/specs/rust-audit-remediation-plan.md`) records exactly that. No non-test caller of
`AabbTree` exists anywhere in the workspace, so the acceleration is invisible to callers
and the public API — the shape orca-gap packet 49 grounds on
(`AabbTree::new(IndexedTriangleSet)`, `closest_point(Point3)`) — is unchanged.

## Decision

1. **A real BVH behind the existing API.** `AabbTree` drops the dead `mesh` field and
   gains private `nodes: Vec<BvhNode>` plus `root: Option<u32>`. `BvhNode` holds
   `bounds: BoundingBox3` and a `Branch { left, right }` / `Leaf { start, len }`
   discriminant; leaves hold at most `LEAF_MAX = 8` triangles. `LEAF_MAX` is a Pinch 'n
   Print constant, not a canonical one — the port's own contract, not
   `src/libslic3r/AABBTreeIndirect.hpp`, is what the packet's criteria pin.
2. **Deterministic median-split build.** The build splits each triangle range on the
   widest axis of the centroid bounds at the median, sorting by `total_cmp` on the
   centroid coordinate (the vertex sum accumulated in `f64` and narrowed to `f32`), then
   `point_cmp` on the centroid, then the original triangle index. No `partial_cmp`, no
   `HashMap` iteration, no `f32` accumulation in the ordering key: the same mesh always
   produces identical node and triangle orders. Node bounds are folded in range order
   exactly like `mesh_bounds`, so the root bound is bit-identical to it; `triangles` is
   permuted into leaf order and `bounds` stays the cached `mesh_bounds` computed before
   the permutation, so `bounds()` cannot drift from its documented contract.
3. **Conservative traversal.** `raycast_all_hits` descends nodes whose AABB the ray
   intersects under an inclusive slab test: each bound is expanded by `RAY_EPSILON`, a
   zero direction component is never divided out (it compares the origin against the
   expanded slab directly, because `1.0 / 0.0` is `inf` and `0.0 * inf` is `NaN`), and
   the ray is treated as the half-line `t >= -RAY_EPSILON` because the per-triangle
   predicate accepts distances down to `-RAY_EPSILON` (clamped to `0.0`). Leaf triangles
   are examined with the existing `ray_triangle_intersection`, and the sort/dedup tail
   (`sort_by(ray_hit_cmp)` + `dedup_by(same_hit)`) is unchanged.
   `closest_point` descends children nearest-first, keyed by the squared distance from
   the query point to the child's AABB (computed through the same `squared_distance` as
   the candidate distances), and prunes a node only when that lower bound is **strictly
   greater** than the best distance so far — equality must descend, because
   `closest_hit_cmp` breaks distance ties on `point_cmp` and an equally-distant candidate
   in a pruned subtree could be the lexicographically smaller winner. The final
   `min_by(closest_hit_cmp)` keeps its shape over the collected candidates.
   `raycast_first_hit` still delegates to `raycast_all_hits(...).into_iter().next()`; it
   is deliberately **not** re-implemented as an early-exit search, because the contract
   is "first after sort and dedup".
4. **Exactness contract, not a tolerance.** Both paths evaluate the same per-triangle
   predicates over the same `Triangle` values and order their output with total
   comparators (`total_cmp` chains ending in `point_cmp`), so a correct pruning traversal
   returns the identical sequence and the packet asserts exact `PartialEq` on
   `Vec<RayHit>` and `Option<ClosestPointHit>`. A tolerance here would hide precisely the
   near-boundary pruning defect the packet exists to prevent.
5. **Retained linear reference.** The pre-acceleration bodies survive as
   `#[doc(hidden)] pub` `AabbTree::raycast_all_hits_reference` and
   `AabbTree::closest_point_reference` (with `///` docs, since `slicer-core` is
   `#![warn(missing_docs)]`), in the shape
   `slicer_core::algos::prepass_slice::min_cost_bridging_candidate_reference` already
   establishes. They are not re-exported from the crate root, and the accelerated paths
   never call them — the prune-economy test makes that mechanically checkable by counting
   examined triangles on both paths with one shared `#[cfg(test)]` thread-local counter
   (compiled out of production and guest builds).
6. **One deliberate behaviour change: the non-finite guard.** A `NaN` or infinite
   component in the ray origin or direction now returns an empty hit vector, and a `NaN`
   or infinite probe returns `None` from `closest_point`, on the accelerated path and the
   reference alike, through one shared guard (`query_is_finite` / `ray_query_is_finite`)
   that runs before any node test. Today a `NaN` was rejected by accident (it survives
   the `det.abs() <= RAY_EPSILON` guard because `NaN <= x` is false and dies one line
   later in the `u` range check), and an infinite direction component is worse: `inv_det`
   becomes `±0.0` and a triangle whose edge products stay finite yields `distance == 0.0`,
   a spurious hit sitting on the ray origin. Neither outcome can be carried into a slab
   test, where `NaN` flips the visit decision, and keeping the two paths apart would make
   the exactness contract conditional. This is the packet's only behaviour change; it is
   pinned by `non_finite_query_inputs` in `crates/slicer-core/tests/aabb_tree_tdd.rs` and
   by the `H-MESH-BVH` differential property.
7. **Registered differential coverage.** `H-MESH-BVH`
   (`test-properties.toml`; charter `docs/testing/properties.md#h-mesh-bvh`) compares the
   accelerated and reference results with exact `==` on random meshes — including the
   skip-invalid-triples arms — and `geometry_controls_bvh_query_mutations` mutant-tests
   the checker itself (dropped hit, extra hit, reordered pair, perturbed distance,
   lexicographically-larger equidistant closest point).

## Rejected alternatives

- **`rstar` (already an unconditional `slicer-core` dependency).** Declined on query
  semantics, never on dependency cost: `crates/slicer-core/src/perimeter_spatial.rs`
  already uses `rstar` for 2D point and segment-edge box queries, but `AabbTree` requires
  slab-pruned 3D ray/triangle intersection for `raycast_all_hits` and a `closest_point`
  that resolves ties through `closest_hit_cmp`'s total order over
  `(squared_distance, point)`. `rstar` provides neither natively — it has no slab-pruned
  ray/triangle kernel, and `nearest_neighbor` returns its own candidate ordering rather
  than honouring a caller-supplied comparator — so adopting it would still mean
  hand-written traversal kernels, now over a heavier node layout than the flat `BvhNode`
  array.
- **SAH-first split.** The deterministic median split is simpler, exactly reproducible,
  and sufficient for the pruning economy the packet pins (a visit count, not a timing
  gate — this repo has no timing gate, and a wall-clock assertion would be flaky on
  shared runners).
- **Early-exit `raycast_first_hit`.** Would change the documented "first after sort and
  dedup" contract for hits that differ by less than `HIT_DEDUP_EPSILON`.
- **Widening `H-MESH-QUERY` instead of a new record.** Its `production_symbol` is
  `slicer_core::transform_point3` and its oracle is a coordinate sign/swap plus
  dimension-derived box geometry; a random-mesh differential oracle would be new generator
  semantics under an unchanged id — exactly the case `generator_version` exists to
  announce — and that charter's acceptance clause (no non-test caller) may not be quietly
  re-scoped.

## Consequences

- Query cost drops from `O(n)` per raycast/closest-point to average-case `O(log n)` with
  bounded leaf examinations, proved by a visit count (fewer than 64 triangles examined
  for a ray hitting one triangle of a 1,024-triangle mesh, against 1,024 for the
  reference) rather than by timing.
- The exact-equality contract means any future pruning regression fails the `H-MESH-BVH`
  registry lane (routine and extended tiers) and the in-file differential tests, not a
  review.
- Shared-predicate limit, stated rather than discovered: the differential property proves
  traversal and pruning equivalence, not the per-triangle predicate, which is shared with
  the reference by design; per-triangle coverage stays in `H-MESH-QUERY` and
  `crates/slicer-core/tests/aabb_tree_tdd.rs`.
- Every guest WASM fingerprint moves on the first edit of `aabb_tree.rs` (all module
  guests depend on `slicer-core` through `slicer-sdk`), so the guest rebuild belongs to
  the packet's verification sequence, not to a later surprise.
- The reference methods add roughly forty lines to `slicer-core`'s wasm32 build and
  enable no feature, least of all `slicer-sdk/test`.

## Conformance notes

- **ADR-0012** (spatial indexing as reconstruction-only Arc companions) is superseded and
  concerns a 2D point-in-region index over an IR; its rejected alternative ("a hand-rolled
  AABB tree … rejected unless a future packet identifies a profile-driven need") does not
  block this packet: `AabbTree` is a pre-existing 3D mesh-triangle type in `slicer-core`,
  stored on no IR, adding no crate dependency, and `LLM-02` is the profile-driven need.
  This ADR supersedes nothing and amends nothing.
- **ADR-0032** states the curled-edge cross-layer lookup is "a linear/bounding-box scan,
  not an AABB tree". That decision stands: this packet does not wire `AabbTree` into
  `overhang_speed` or any cross-layer path.
- **ADR-0031**'s "AABB-prefilter" on facet classification is a 2D bounding-box filter,
  unrelated to this type.
- **ADR-0004** puts test-support APIs in `slicer_sdk::test_support` behind the `test`
  feature. The retained reference is not that: it is a production algorithm kept as an
  oracle, carries no thread-local or fixture state, and its in-tree precedent is
  `min_cost_bridging_candidate_reference`. ADR-0004's guest-build constraint stays
  satisfied.
- **ADR-0033** bridges `host-algos`-gated algorithms across WIT. Nothing here needs a
  bridge: `aabb_tree` is pure `f32` arithmetic with no `rayon`/`boostvoronoi` edge.
- **ADR-0064 / ADR-0065** govern the tests: the six pre-existing
  `crates/slicer-core/tests/aabb_tree_tdd.rs` tests and the in-file dedup test are
  retained unmodified (each names the regression input that would slip through without
  it), and every test this packet adds names its own regression input and passes
  `cargo xtask check-test-quality` with no waiver.

## Cross-references

- `docs/spec_packets/rust-audit-remediation_13_aabb-tree-bvh/packet.spec.md` — the packet
  this ADR records (design notes D1–D9, acceptance criteria AC-1…AC-N4).
- `docs/specs/rust-audit-remediation-plan.md` §`LLM-02` — the census row this closes.
- `docs/testing/properties.md#h-mesh-bvh` — the differential property charter.
- `crates/slicer-core/src/aabb_tree.rs` — the implementation.
