# Implementation Plan: aabb-tree-bvh

Ordering constraints, and why this packet's red is structural rather than behavioural:

- **Red-green for a pure refactor.** Nothing in the tree observes the linear scan
  behaviourally: `raycast_all_hits` and its reference agree trivially before the traversal
  changes, and no timing assertion is allowed. The one honest failing-first artifact is the
  prune-economy test: Step 1 instruments the *current* per-triangle loop and asserts fewer
  than 64 examined triangles, which fails at 1,024 on the scan and passes once Step 3 lands
  the traversal. Write that test first and keep the failing log.
- **Steps 1-3 must stay in this order.** The visit counter has to exist before the loop it
  counts is replaced; the reference has to be extracted from the current bodies before they
  are replaced; and the structural tests need node storage, which only Step 3 adds.
- **Registry and test land together.** `xtask`'s property census fails both ways: a
  `proptest_*` test with no record is `unregistered_property_test`, and a record with no
  test is `missing_property_execution`. Step 7 is one atomic step.
- **`crates/slicer-core/Cargo.toml` is not edited.** The new modules live inside the
  existing `property_geometry` and `property_geometry_controls` targets, and
  `crates/slicer-core/tests/aabb_tree_tdd.rs` is auto-discovered.
- **Guest rebuild is last and once.** Every `modules/core-modules/*/wit-guest` closure walks
  `module -> slicer-sdk -> slicer-core`, so all 24 guests go stale on the first edit of
  `aabb_tree.rs`; Step 9 does the single rebuild after the source work is finished.

## Step 1: Instrument the current scan and pin the prune economy (red)

- Objective: create the failing-first artifact. A thread-local visit counter counts what the
  linear scan really examines, and a unit test demands that it stop examining everything.
- Surface:
  - `crates/slicer-core/src/aabb_tree.rs`: a `#[cfg(test)] thread_local!` counter
    `TRIANGLES_EXAMINED: std::cell::Cell<usize>` with `#[cfg(test)]` helpers
    `reset_triangles_examined()` / `triangles_examined()`, incremented once per triangle
    inside `raycast_all_hits`'s current `self.triangles.iter().filter_map(...)` loop. The
    counter belongs to the loop, not to the method name: Step 2 moves that loop into
    `raycast_all_hits_reference` with the increment intact, and Step 3 adds a second
    increment to the pruned traversal, so both paths are counted by the same counter.
  - `crates/slicer-core/src/aabb_tree.rs` `#[cfg(test)] mod tests`: a `grid_mesh` fixture
    that emits exactly 1,024 triangles (a 32x16 quad grid, unique `f32` vertices on a
    half-millimetre lattice, two triangles per cell) and the test
    `raycast_examines_a_bounded_number_of_triangles`, which resets the counter,
    casts a unit `+Z` ray through the centre of exactly one cell, and asserts the count is
    below 64.
- Verify: `cargo test -p slicer-core --lib aabb_tree 2>&1 | tee target/test-output.log`
- Done when: the new test fails reporting an examined count of 1,024 against the required
  64, the log is kept as the failing-first evidence, and
  `raycast_all_hits_deduplicates_coplanar_face_hits` still passes. The thread-local rests
  here rather than a plain static so parallel libtest threads cannot interfere.

## Step 2: Retain the linear reference and make non-finite queries total

- Objective: keep the pre-acceleration algorithms as the differential oracle before the
  accelerated paths replace them, and land the packet's one deliberate behaviour change here
  so both paths carry it from the same commit.
- Surface:
  - `crates/slicer-core/src/aabb_tree.rs` `AabbTree`: add
    `#[doc(hidden)] pub fn raycast_all_hits_reference(&self, origin: Point3, dir: Point3) -> Vec<RayHit>`
    and
    `#[doc(hidden)] pub fn closest_point_reference(&self, point: Point3) -> Option<ClosestPointHit>`
    whose bodies are the current `raycast_all_hits` and `closest_point` bodies moved, then make
    `raycast_all_hits` and `closest_point` delegate to them.
  - `crates/slicer-core/src/aabb_tree.rs`: one private `fn query_is_finite(point: Point3) -> bool`
    (and the ray variant that checks both arguments), called as the first statement of all four
    query entry points, returning an empty vector or `None` for a non-finite query. This is the
    packet's only behaviour change: today a `NaN` is rejected accidentally by the `u` range
    check and an infinite direction component can mint a distance-`0.0` hit at the origin.
- New contract: the two `_reference` signatures above. `#[doc(hidden)] pub` in the shape
  `slicer_core::algos::prepass_slice::min_cost_bridging_candidate_reference` already uses; not
  re-exported from `crates/slicer-core/src/lib.rs`.
- Fallout: `crates/slicer-core/src/lib.rs` is `#![warn(missing_docs)]`, so both functions carry
  `///` docs explaining they are the retained oracle. The visit counter follows the loop
  rather than the entry point, and both query bodies are meant to count: at this step Step 1's
  increment moves with the scan into `raycast_all_hits_reference`, and `raycast_all_hits`
  inherits the same count by delegation; Step 3 then replaces that delegation with the pruned
  traversal and adds its own increment there, which is what makes the two counts diverge. The
  test resets with `reset_triangles_examined()` before each call, so the two counts are
  independent measurements. A counter wired only into the accelerated entry point would report
  `0` from the reference, which breaks AC-2's non-vacuity half (`raycast_all_hits_reference`
  must report `1,024`) and leaves `raycast_all_hits`'s "fewer than 64" assertion with nothing
  to prove pruning against. No existing test feeds a non-finite query, so the guard changes no
  green test, and `docs/adr/0079-*` (Step 6) must record it.
- Verify: `cargo test -p slicer-core --test aabb_tree_tdd 2>&1 | tee target/test-output.log`
  and `cargo test -p slicer-core --lib aabb_tree 2>&1 | tee target/test-output.log`
- Done when: every pre-existing test passes unchanged, Step 1's test is still red for the same
  reason (the accelerated path is still the scan), and a manual `NaN`-direction call returns
  empty from both the entry point and the reference.

## Step 3: Build the hierarchy and traverse it for raycasts

- Objective: replace the linear raycast with a BVH traversal and delete the dead `mesh`
  field, which is what makes the type an acceleration structure rather than a scan with a
  spare field.
- Surface:
  - `crates/slicer-core/src/aabb_tree.rs`: private `struct BvhNode { bounds: BoundingBox3,
    kind: BvhNodeKind }` with `enum BvhNodeKind { Branch { left: u32, right: u32 }, Leaf {
    start: u32, len: u32 } }`; `const LEAF_MAX: usize = 8`; `build_bvh(&mut Vec<Triangle>,
    &mut Vec<BvhNode>) -> Option<u32>` doing the recursive median split (widest centroid
    axis, `total_cmp` with `point_cmp` then original index as tie-breaks, centroid mean
    computed in `f64`); `AabbTree` drops `mesh: IndexedTriangleSet` and gains `nodes:
    Vec<BvhNode>` plus `root: Option<u32>`.
  - `AabbTree::raycast_all_hits`: traverse `nodes` with the conservative slab test, examine
    leaf triangles with the existing `ray_triangle_intersection`, incrementing
    `TRIANGLES_EXAMINED` once per triangle actually examined so the accelerated path stops
    inheriting the reference's count, then keep the existing `sort_by(ray_hit_cmp)` +
    `dedup_by(same_hit)` tail unchanged. Keep Step 2's non-finite guard as the first
    statement; the per-axis slab test never divides by a zero direction component and expands
    each bound by `RAY_EPSILON` with inclusive comparisons.
  - `crates/slicer-core/src/aabb_tree.rs` module doc and the `AabbTree` doc: replace the
    "Minimal TASK-014 mesh-query API scaffolding" sentence with a description of the built
    hierarchy, the deterministic build and the average-case query cost.
  - `crates/slicer-core/src/aabb_tree.rs` `#[cfg(test)] mod tests`: add
    `bvh_structure_partitions_every_triangle` (AC-1) and extend
    `raycast_examines_a_bounded_number_of_triangles` with the non-vacuity half: call
    `reset_triangles_examined()`, call `raycast_all_hits`, assert fewer than 64; then reset
    again, call `raycast_all_hits_reference` on the same tree and assert exactly 1,024
    (AC-2). The second reset is load-bearing — without it the reference count accumulates on
    top of the accelerated count and the control proves nothing.
- Fallout: `#[derive(Debug, Clone)]` on `AabbTree` still holds (`BvhNode` derives both);
  the two `let _ = &self.mesh;` statements are deleted with the field, and no test
  constructs `AabbTree` with a struct literal, so there is no literal site to update.
  `closest_point` intentionally stays on the reference until Step 4, which keeps the tree
  compiling and every contract test green.
- Verify: `cargo test -p slicer-core --lib aabb_tree 2>&1 | tee target/test-output.log` and
  `cargo test -p slicer-core --test aabb_tree_tdd 2>&1 | tee target/test-output.log`
- Done when: the prune-economy test flips green (fewer than 64 examined versus 1,024 for the
  reference), the structural test passes, and the six pre-existing contract tests still pass
  with unedited bodies.

## Step 4: Traverse the hierarchy for closest-point

- Objective: finish the acceleration so `closest_point` also stops scanning, without
  changing which point wins a distance tie.
- Surface:
  - `crates/slicer-core/src/aabb_tree.rs` `AabbTree::closest_point`: nearest-first descent
    ordered by squared AABB distance (`0.0` inside a node), pruning only when the node's
    lower bound is **strictly greater** than the best `squared_distance`, then
    `min_by(closest_hit_cmp)` over the collected candidates.
  - `crates/slicer-core/src/aabb_tree.rs` `#[cfg(test)] mod tests`: add
    `closest_point_tie_break_and_dedup` (AC-N4) with a fixture of two triangles whose
    closest points are equidistant from the probe and a third coincident pair for the
    dedup arm.
- Verify: `cargo test -p slicer-core --lib aabb_tree 2>&1 | tee target/test-output.log`
- Done when: the tie-break test passes with the lexicographically smaller point winning, and
  the accelerated result equals `closest_point_reference` on the same fixture.

## Step 5: Pin the negative contracts in the integration binary

- Objective: state in the public contract's own test file that near-degenerate and
  non-finite queries cannot be made to misbehave by a pruning structure.
- Surface:
  - `crates/slicer-core/tests/aabb_tree_tdd.rs`: add `bvh_degenerate_and_invalid_inputs`
    (AC-N1), `ray_parallel_and_zero_direction` (AC-N2) and `non_finite_query_inputs`
    (AC-N3, covering `NaN` and `+/-inf` in both the origin and the direction, plus a
    non-finite `closest_point` probe). Each asserts the accelerated entry point and the
    matching `_reference` call agree, so the file documents both that the new traversal is
    safe and that the guard from Step 2 applies to one shared predicate. Reuse the existing
    `assert_close`/`assert_point3` helpers; do not modify the six existing test bodies.
- Verify: `cargo test -p slicer-core --test aabb_tree_tdd 2>&1 | tee target/test-output.log`
- Done when: all nine tests pass; a temporary assertion that a `NaN` direction returns a hit
  or that a parallel ray intersects makes the corresponding test fail (sanity-check the
  assertions are not vacuous, then revert).

## Step 6: Record the decision

- Objective: make the structure choice reviewable without reading the code, and record why
  the superseded ADR-0012 does not forbid it.
- Surface:
  - `docs/adr/0079-aabb-tree-bvh-acceleration.md` (new; `0079` is the reservation — `0078` is
    taken by `rust-audit-remediation_02_live-bugs-and-soundness`'s
    `0078-paint-derived-tool-tie-break.md` — so confirm the free number first with
    `ls docs/adr | tail -1` and renumber every reference in this packet if it is taken):
    status, context (`LLM-02`, the two `let _ = &self.mesh;` statements, the "scaffolding"
    module doc), decision (median-split BVH, `LEAF_MAX = 8` as a PnP constant, deterministic
    `total_cmp` build, conservative slab test, strict-greater closest-point pruning, retained
    linear reference), the non-finite guard as the packet's one deliberate behaviour change
    with the accidental-`NaN`-and-spurious-`inf`-hit evidence for it, rejected alternatives
    (`rstar` — already an unconditional `slicer-core` dependency for
    `perimeter_spatial.rs`'s 2D boxes, declined on query semantics because it offers no
    slab-pruned ray/triangle kernel and its nearest-neighbour cannot honour
    `closest_hit_cmp`'s tie-break, **not** on dependency cost; SAH-first; early-exit
    `raycast_first_hit`), consequences (exact-equality
    contract, shared-predicate limit, every guest fingerprint moves), and the conformance note
    for ADR-0012 (superseded), ADR-0032 (untouched), ADR-0004 (reference is production, not
    `test_support`) and ADR-0064 (retained tests).
- Verify: `rg -q 'raycast_all_hits_reference' docs/adr/0079-aabb-tree-bvh-acceleration.md`
- Done when: the ADR names every symbol the packet touches and each pre-existing ADR it was
  checked against (0012, 0032, 0004, 0064).

## Step 7: Register the differential property and its charter

- Objective: put the traversal equivalence under a registered, measured property so a future
  pruning regression is caught by a lane rather than by review.
- Surface:
  - `crates/slicer-core/tests/property_geometry_common/mesh_bvh.rs` (new):
    `PROPERTY_ID = "H-MESH-BVH"`, `TEST_NAME = "proptest_bvh_matches_linear_reference"`;
    `RawBvhBounds { max_abs_mm, max_triangles, max_queries }` read through the existing
    `property_geometry_common::bounds` helpers and validated by `checked_limits` (reject
    zero, out-of-range and too-small values before sampling); a `BvhCase` strategy pairing a
    generated `IndexedTriangleSet` with generated queries; `check_differential(case,
    accelerated, reference, accelerated_closest, reference_closest) -> Result<(), String>`
    that first asserts the accelerated hit list is ordered by distance then point and carries
    no consecutive duplicates under the `same_hit` rule (distance and all three point
    components within `1e-5`), then compares both sides with exact `==`; `check_scene`;
    `deterministic_witnesses` (empty tree, unit cube, equidistant pair, one
    out-of-range-index mesh, one `NaN`-vertex mesh); and `run_property` using
    `PropertyRun::new(PROPERTY_ID, TEST_NAME)` plus `run.check`.
  - `crates/slicer-core/tests/property_geometry_common/mod.rs`: add `pub mod mesh_bvh;` in
    alphabetical position.
  - `crates/slicer-core/tests/property_geometry.rs`: add
    `#[test] fn proptest_bvh_matches_linear_reference()` delegating to
    `property_geometry_common::mesh_bvh::run_property()`.
  - `test-properties.toml`: one `[[property]]` block with `id = "H-MESH-BVH"`, `package =
    "slicer-core"`, `target_kind = "test"`, `target_name = "property_geometry"`,
    `test_name = "proptest_bvh_matches_linear_reference"`, `production_symbol =
    "slicer_core::aabb_tree::AabbTree::raycast_all_hits"`, `production_path =
    "crates/slicer-core/src/aabb_tree.rs"`, `features = ["slicer-core/property_testing",
    "slicer-core/host-algos"]`, `requires_host_algos = true`, `requires_scad = false`,
    `generator_version = 1`, `charter = "docs/testing/properties.md#h-mesh-bvh"`, with
    `[property.routine]` 64 cases and `[property.extended]` 512 cases, both
    `max_local_rejects = 0`, `max_global_rejects = 0`, `max_flat_map_regens = 0`,
    `max_default_size_range` 32 / 128, `max_shrink_iters` 64 / 256, `max_shrink_time_ms = 0`,
    `rng_algorithm = "chacha"`, `isolation = "in_process"`, `timeout_ms = 0`, routine
    `bounds = { max_abs_mm = 8, max_triangles = 12, max_queries = 8 }` and extended
    `bounds = { max_abs_mm = 16, max_triangles = 32, max_queries = 16 }`.
  - `docs/testing/properties.md`: the `## H-MESH-BVH` charter after `H-MESH-QUERY`, with the
    eleven subsections the neighbouring charters use. The `Oracle` and `Tolerance`
    subsections must state the shared-per-triangle-predicate limit and that the comparison is
    exact `PartialEq` with no envelope; `Execution` records the measured run.
- Fallout: the census scans the built `property_geometry` target, so the record and the
  `proptest_` function must be added in this one step; `check-test-quality` scans this test
  code, so the checker's assertions must name the compared surface rather than assert a
  single path (no waiver should be needed).
- Verify: `cargo xtask test --summary --properties --property H-MESH-BVH --tier routine 2>&1 | tee target/test-output.log`
- Done when: the lane reports 64 accepted cases for `H-MESH-BVH`, the log has no
  `unregistered_property_test` or `missing_property_execution` token, and grepping
  `test-properties.toml` for the id and `docs/testing/properties.md` for the heading both
  succeed.

## Step 8: Add the deterministic mutation control

- Objective: prove the differential checker can fail, so the property is not a green wall.
- Surface:
  - `crates/slicer-core/tests/property_geometry_common/controls_bvh_query.rs` (new): one
    fixture tree that the real SUT and `raycast_all_hits_reference` both pass through
    `mesh_bvh::check_differential`, then five mutant arms that must be rejected with
    distinct messages — a dropped hit, a fabricated extra hit, two hits swapped out of
    order, one distance perturbed by `1e-3`, and a `closest_point` answer replaced by the
    lexicographically larger of two equidistant candidates. Reuse
    `controls_slice_query::must_reject`'s pattern (local helper) for the message assertion.
  - `crates/slicer-core/tests/property_geometry_common/mod.rs`: add
    `pub mod controls_bvh_query;`.
  - `crates/slicer-core/tests/property_geometry_controls.rs`: add
    `#[test] fn geometry_controls_bvh_query_mutations()`.
- Verify: `cargo test -p slicer-core --features property_testing,host-algos --test property_geometry_controls 2>&1 | tee target/test-output.log`
- Done when: the new control test passes, each mutant carries its own distinct rejection
  needle, and deleting the orderedness assertion in `check_differential` makes the reorder
  arm fail (confirm, then restore).

## Step 9: Rosters, guest rebuild and full gates

- Objective: make the documentation match the registry and leave the tree fresh for the next
  packet.
- Surface:
  - `docs/testing/proptest-rollout-evidence.md`: add `H-MESH-BVH` to the `H-MESH` family row
    and a per-record row (package, target, test name, features, no SCAD, routine and extended
    profiles, production symbol).
  - `docs/testing/proptest-geometry-evidence.md`: add rows to the profiles table, the
    independent-oracle table (reference: retained linear scan; limit: shared per-triangle
    predicate) and the measurement table, using the numbers the Step 7 runs actually
    produced rather than estimates.
  - `crates/slicer-core/src/aabb_tree.rs`: no further change; confirm the module doc no longer
    says "scaffolding".
- Verify: `cargo xtask build-guests --check`; then `cargo xtask build-guests`; then
  `cargo xtask build-guests --check` again (expect exit `1`, then `0`), followed by
  `cargo build --workspace`, `cargo check --workspace --all-targets`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo xtask check-literals`, `cargo xtask check-test-quality`,
  `cargo test -p slicer-core --test aabb_tree_tdd 2>&1 | tee target/test-output.log`,
  `cargo xtask test --summary --properties --property H-MESH-QUERY --tier routine 2>&1 | tee target/test-output.log`
  and `cargo xtask test --summary --properties --property H-MESH-BVH --tier extended 2>&1 | tee target/test-output.log`.
- Done when: every command exits `0`, the second freshness check is exit `0`, and the closing
  implementer records `git rev-parse HEAD` plus the verification commands in the `#13` Ledger
  row of `docs/specs/rust-audit-remediation-plan.md` (this authoring packet does not edit that
  file).
