# Implementation Plan: simplify-tolerance

TDD order is load-bearing here: Step 1 must land the failing-first owner tests before any call site moves, and Steps 2–5 each re-point one call site at the already-proven owner, so a red test at any later step is a wiring bug rather than an algorithm bug. Steps 2 and 3 are independent of each other but both depend on Step 1; do not reorder Step 4 before Step 2, because the cross-crate pins it rewires compare the SDK arm against the host impl and would otherwise pin a half-moved tree.

Two facts every step depends on:

- `slicer_core::polygon_ops` is **not** gated behind `host-algos` (ADR-0049's Context: `clipper2-rust` compiles to wasm32, and `polygon_ops` is the ungated polygon math). `crates/slicer-sdk/Cargo.toml` depends on `slicer-core` unconditionally and adds `host-algos` only under `cfg(not(target_arch = "wasm32"))`, so the native arm can call the owner directly.
- `cargo xtask build-guests --check` answers by **exit code**: `0` fresh, `1` stale, `3` infrastructure error. Never grep for `STALE:` to decide freshness.

Two neighbour packets edit the same files with additive changes in different functions, so a rebase against either is textual: `rust-audit-remediation_08_numeric-and-allocator-hardening` edits `signed_area_points` and its tests in `crates/slicer-core/src/polygon_ops.rs`, and `rust-audit-remediation_10_transform-and-coord-ssot` edits `result_width_mm` in `crates/slicer-sdk/src/host_batch.rs`. Status re-derived at planning time: packet 10 has already landed in this branch (its `result_width_mm` edit is in the tree), so no rebase against it is needed; packet 08 was still `draft` (re-derive before dispatch) and is the only pending neighbour. Packet 10 kept `slicer_ir::UNITS_PER_MM` as the factor owner this packet's conversion reads, so the two agree by construction; neither renames it.

## Step 1: One owner in `slicer-core::polygon_ops`

- Objective: give the mm-facing simplify contract a single implementation, replacing the unreachable open-polyline DP inside `expolygons_simplify` with the canonical ring-closing DP. The tests here are the packet's failing-first tests: write them against `simplify_polygon_mm` and watch them fail to compile/assert before the body exists.
- Surface:
  - `crates/slicer-core/src/polygon_ops.rs` `simplify_polygon_mm`: new `pub` function. `if tolerance_mm > 0.0` → `simplify_ring_rdp(ring, f64::from(tolerance_mm) * slicer_ir::UNITS_PER_MM)`; else → `drop_collinear_vertices(ring)`. Return the ring unchanged when `points.len() < 3`. `UNITS_PER_MM` is already `f64`, so no cast.
  - `crates/slicer-core/src/polygon_ops.rs` `simplify_ring_rdp`: new private function holding the canonical shape — early-return `len < 3`, push `points[0]`, iterative-stack DP over the closed slice with `keep[0]`/`keep[last]` pre-set, pop the duplicate. Distance is the clamped point-to-segment projection (`t.clamp(0.0, 1.0)`) with a point-distance fallback when the segment length is zero, and every coordinate is cast to `f64` **before** subtracting.
  - `crates/slicer-core/src/polygon_ops.rs` `drop_collinear_vertices`: new private function carrying today's SDK-arm algorithm (repeat-until-stable, `keep[i]` from neighbours `i-1`/`i`/`i+1`), with the cross product computed as `i128` after casting each coordinate to `i128` before subtracting.
  - `crates/slicer-core/src/polygon_ops.rs` `expolygons_simplify` and the existing private `simplify_polygon`/`rdp`: the private `simplify_polygon` becomes a call to `simplify_ring_rdp` and the private `rdp` is deleted. Keep the private `simplify_polygon` out of the public surface — `expolygons_simplify` stays the ExPolygon entry point.
  - `crates/slicer-core/src/polygon_ops.rs` `#[cfg(test)] mod tests`: the seven tests of AC-1/AC-2/AC-3/AC-4/AC-N1/AC-N2/AC-N3 (`simplify_polygon_mm_drops_a_bump_within_tolerance`, `..._non_positive_tolerance_is_the_collinear_drop`, `..._sub_unit_tolerance_is_not_quantised`, `..._preserves_the_start_vertex_and_input_order`, `..._extreme_tolerances_never_grow_the_ring`, `..._degenerate_and_extreme_inputs`, `..._never_invents_a_vertex`), each asserting literal point lists. Update the stale KEEP-review comment above `expolygons_simplify_preserves_square`, which currently reads "distinct from the SDK inline collinear drop" and will be false once both are one function.
- New contract:
  ```rust
  /// Simplify a polygon ring to a Douglas-Peucker tolerance given in millimetres.
  ///
  /// `tolerance_mm > 0.0` runs canonical `Polygon::simplify`: the ring is
  /// closed, Douglas-Peucker'd as an open polyline, and the duplicated closing
  /// vertex dropped. Zero, negative and `NaN` tolerances take the exact
  /// collinear-drop path, which is this function's pre-`INC-06` behaviour.
  #[must_use]
  pub fn simplify_polygon_mm(polygon: &Polygon, tolerance_mm: f32) -> Polygon;
  ```
  The tolerance is converted in `f64` (`f64::from(tolerance_mm) * UNITS_PER_MM`, no integer round trip), never through `mm_to_units`, so a sub-unit tolerance is not quantised to a zero or one-unit epsilon (packet D4).
- Fallout: `expolygons_simplify`'s results change for rings whose first and last vertices are not extreme, because it now closes the ring. It has one reference — its own unit test `expolygons_simplify_preserves_square`, which asserts `points.len() >= 4` and stays green. No other struct-literal site, constant or fixture asserts a value this step changes.
- Verify: `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm 2>&1 | tee target/test-output.log | tail -5`, then the whole module: `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests 2>&1 | tee target/test-output.log | tail -5`.
- Done when: all seven new tests pass, `expolygons_simplify_preserves_square`, `remove_small_removes_small_holes` and `remove_duplicates_collapses_runs` stay green, the private `rdp` is gone, and `rg 'fn rdp\(' crates/slicer-core/src/polygon_ops.rs` is empty.

## Step 2: Native SDK arm delegates, batch gains its first test

- Objective: delete the SDK's inline collinear-drop copy so the native arm and the future host impl cannot drift, and give `simplify_polygon_batch` the coverage it has never had.
- Surface:
  - `crates/slicer-sdk/src/host.rs` `simplify_polygon`: the `#[cfg(not(target_arch = "wasm32"))]` arm becomes one call to `slicer_core::polygon_ops::simplify_polygon_mm(polygon, tolerance_mm)`. Delete the `let _ = tolerance_mm;` line, the `while changed` loop and the `i128` cross-product block with it. Rewrite the doc comment above it: the parameter is no longer reserved.
  - `crates/slicer-sdk/src/host.rs` module doc: the `simplify_polygon` bullet already says the geometry helpers "delegate to `slicer_core::polygon_ops`, the same crate the host uses, ensuring SDK and host produce identical results" — that sentence becomes true rather than aspirational; leave it, but confirm it is still accurate after the edit.
  - `crates/slicer-sdk/src/host_batch.rs` `SimplifyRequest::tolerance_mm`: doc comment becomes `/// Douglas-Peucker tolerance in millimetres; zero or negative keeps exact collinearity.` (the "Reserved" sentence goes).
  - `crates/slicer-sdk/src/host_batch.rs` `simplify_polygon_batch`: no body change — its native arm already maps `crate::host::simplify_polygon`, so it inherits the fix. Do not "optimise" it into a second direct call.
  - `crates/slicer-sdk/tests/host_wrappers_tdd.rs`: add `simplify_polygon_honours_a_positive_tolerance` (AC-5) and `simplify_polygon_batch_honours_each_items_tolerance` (AC-6). Gains a `use slicer_sdk::host_batch::{simplify_polygon_batch, SimplifyRequest};` beside the existing `host` import. Rewrite the two KEEP-review comment blocks above the existing tests so they no longer claim the tolerance is reserved, while keeping the reason both copies of the *test* stay (native-path regression visibility).
- Fallout: none in production — the wrapper's public signature, its wasm arm and every caller are unchanged. The two existing tests keep their bodies and expected values.
- Verify: `mkdir -p target && cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- simplify_polygon 2>&1 | tee target/test-output.log | tail -5`, then the whole binary: `mkdir -p target && cargo test -p slicer-sdk --features test --test host_wrappers_tdd 2>&1 | tee target/test-output.log | tail -5`.
- Done when: the two new tests and both pre-existing `simplify_polygon*` tests pass, and `rg 'let _ = tolerance_mm' crates/slicer-sdk/src/host.rs` is empty.

## Step 3: Host WIT impls delegate, private copy deleted

- Objective: make the host forms route through the same owner and remove the second collinear-drop copy, then re-point the cross-crate pins at the real host path.
- Surface:
  - `crates/slicer-wasm-host/src/host.rs` `Host::simplify_polygon`: rename `_tolerance_mm` to `tolerance_mm`, convert `hs::Polygon` → `slicer_ir::Polygon` inline (map `points` to `slicer_ir::Point2 { x, y }`), call `slicer_core::polygon_ops::simplify_polygon_mm`, convert back inline. Do **not** add converters to `crates/slicer-wasm-host/src/marshal/leaf.rs` (merge hotspot shared with orca-gap packet 54).
  - `crates/slicer-wasm-host/src/host.rs` `Host::simplify_polygon_batch`: item closure becomes `|r| { let ring = <inline convert>(&r.polygon); <inline convert back>(&slicer_core::polygon_ops::simplify_polygon_mm(&ring, r.tolerance_mm)) }`. The cost function stays `|r| r.polygon.points.len() as u64`; do not change the fan-out model (ADR-0049).
  - `crates/slicer-wasm-host/src/host.rs` `simplify_polygon_collinear`: deleted, together with its doc comment.
  - `crates/slicer-wasm-host/src/host.rs` `#[cfg(test)] mod tests` → `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop`: keep the name, keep the five cases and the literal primary expectation, and change `host_points` to drive `hs::Host::simplify_polygon(&mut ctx, …)` through a `HostExecutionContextBuilder::new("test-mod", 0.0, 0.0).build()` context instead of calling the deleted private helper. The `hs` alias is already available in the crate.
  - `crates/slicer-wasm-host/src/host.rs` `#[cfg(test)] mod tests` → new `sdk_native_simplify_polygon_matches_wasm_host_rdp` (AC-10).
  - `crates/slicer-wasm-host/tests/contract/host_services_tdd.rs`: add `host_simplify_polygon_honours_a_positive_tolerance` (AC-7) and `host_simplify_polygon_batch_honours_each_items_tolerance` (AC-8), using the file's existing `use slicer_wasm_host::host::layer::slicer::common::host_services as hs;` idiom and `HostExecutionContextBuilder`.
- Fallout: `simplify_polygon_collinear`'s only other caller is the batch impl in the same file, so the deletion must land in this step; the `--lib` pin test must be rewired in the same edit or the crate stops compiling. `slicer-wasm-host`'s `slicer-core` dependency already enables `host-algos`, so no manifest change. No WIT file, version constant or struct literal is touched.
- Verify: `mkdir -p target && cargo test -p slicer-wasm-host --lib -- sdk_native_simplify_polygon 2>&1 | tee target/test-output.log | tail -5`, then `mkdir -p target && cargo test -p slicer-wasm-host --test contract -- host_simplify 2>&1 | tee target/test-output.log | tail -5`.
- Done when: both `--lib` pins and both new contract tests pass, and `rg 'simplify_polygon_collinear' crates/ modules/` returns nothing.

## Step 4: Bridge the tolerance across the real WIT boundary

- Objective: prove the parameter survives marshalling in the direction a guest actually uses, which no existing test does.
- Surface:
  - `crates/slicer-wasm-host/test-guests/sdk-host-bridge-guest/src/lib.rs`: keep the existing `host::simplify_polygon(&square.contour, 0.0)` probe and its `simplify_points={}` field. Add the AC-1 ring — `[(0,0), (50_000,200), (100_000,0), (100_000,100_000), (0,100_000)]`, a square with a 200-unit bump on its bottom edge — plus `let rdp = host::simplify_polygon(&bump_ring, 0.05);` and a `simplify_rdp_points={}` field in the same `format!`. The guest must keep emitting one diagnostic.
  - `crates/slicer-runtime/tests/integration/host_bridge_roundtrip_tdd.rs` `host_bridge_roundtrip`: keep the existing `simplify_points=4` assertion and add `assert!(message.contains("simplify_rdp_points=4"), …)` with a message naming the 5-vertex input, so the assertion documents that a collinear-only implementation would report 5.
- Fallout: the guest is inside `crates/slicer-wasm-host/test-guests/**`, so its `.component.wasm` is stale after this edit and `host_bridge_roundtrip` fails on instantiation until `cargo xtask build-guests` (or `--force`) rebuilds it. The consumer's existing `simplify_points=4` expectation is deliberately unchanged — the `0.0` probe keeps pinning the collinear path end-to-end.
- Verify: `cargo xtask build-guests --check; echo "exit=$?"` (rebuild if `1`), then `mkdir -p target && cargo test -p slicer-runtime --test integration -- host_bridge_roundtrip 2>&1 | tee target/test-output.log | tail -5`.
- Done when: both bridge tests pass against fresh artifacts and `cargo xtask build-guests --check` exits `0`.

## Step 5: `tree-support-planner` — correct the stale rationale, pin the retained copy

- Objective: keep the guest DP (D5) but stop it publishing a false statement about the host service, and make its agreement with the shared owner a test rather than an assumption.
- Surface:
  - `modules/core-modules/tree-support-planner/src/lib.rs` `douglas_peucker_open`: replace the "`host::simplify_polygon` ignores its `tolerance_mm` argument on both the wasm and the native path" rationale with the retained reasons — one WIT crossing per ring inside prepass's hottest item (ADR-0049's measurement), and the fact that `expolygons_simplify`'s below-three-vertex ring filter has no host-service equivalent. Keep the explicit-stack paragraph: it is still the reason the recursion is iterative.
  - `modules/core-modules/tree-support-planner/src/lib.rs` `simplify_ring`: same comment correction; state that its output is pinned equal to `slicer_core::polygon_ops::simplify_polygon_mm` by the new test.
  - `modules/core-modules/tree-support-planner/src/lib.rs` `mod tests`: new `simplify_ring_matches_slicer_core_simplify_polygon_mm` (AC-12). `units_to_mm` takes `i64`, so convert the `f64` epsilon to `f32` millimetres by dividing by `slicer_ir::UNITS_PER_MM` and narrowing, then let `simplify_polygon_mm` multiply it back; choose the ring table so no vertex distance equals the tolerance, so the round trip cannot decide a comparison (integer-lattice distances, gap ≥ 500 units).
- Fallout: none in production behaviour — no call site, no fixture, no serialized output changes. The module's existing `douglas_peucker_*` and `expolygons_simplify_*` tests keep their bodies and expected values.
- Verify: `mkdir -p target && cargo test -p tree-support-planner --lib -- simplify_ring 2>&1 | tee target/test-output.log | tail -5`, then the module's whole suite: `mkdir -p target && cargo test -p tree-support-planner 2>&1 | tee target/test-output.log | tail -5`.
- Done when: the drift pin passes, the module's existing `simplify_ring`/`douglas_peucker`/`expolygons_simplify` tests stay green, and `rg 'ignores its .tolerance_mm' modules/` returns nothing.

## Step 6: Register the property, its charter, and its control

- Objective: give the branch rule and the two-form agreement randomized coverage under the registry, plus a control that proves the oracle can fail.
- Surface:
  - `crates/slicer-wasm-host/Cargo.toml`: new `[[test]] name = "property_host_services" path = "tests/property_host_services.rs" required-features = ["property_testing"]`, with a comment naming this packet, mirroring the `property_prepass` entry's shape.
  - `crates/slicer-wasm-host/tests/property_host_services.rs`: `mod property_host_services_common;`, `#[test] fn proptest_simplify_polygon_parity()` delegating to `property_host_services_common::parity::run_property()` and panicking with `H-SIMPLIFY-PARITY failed: {error}`, plus `#[test] fn simplify_polygon_parity_controls_reject_wrong_branches()` (AC-N4).
  - `crates/slicer-wasm-host/tests/property_host_services_common/mod.rs` (`pub mod parity;`) and `.../parity.rs`: the model. `PropertyRun::new("H-SIMPLIFY-PARITY", "proptest_simplify_polygon_parity")`, `run.bound(..)` for `max_vertices`, `max_abs_units`, `max_batch_items`, then `run.check` over the ring/tolerance/batch strategy. Oracles: an independent collinear filter written from the definition; a clamped point-to-segment distance for the Hausdorff check; a subsequence/order check. Compare `slicer_sdk::host::simplify_polygon` / `simplify_polygon_batch` against `hs::Host::simplify_polygon` / `simplify_polygon_batch`.
  - `test-properties.toml`: the `H-SIMPLIFY-PARITY` record (keys per AC-13) with `routine` and `extended` profiles — `cases` 64/1024, rejection budgets 0, `max_default_size_range` 32/256, `max_shrink_iters` 64/256, `max_shrink_time_ms` 0, `rng_algorithm = "chacha"`, `isolation = "in_process"`, `timeout_ms = 0`, `bounds = { max_vertices = 32, max_abs_units = 200000, max_batch_items = 8 }`.
  - `docs/testing/properties.md`: the `## H-SIMPLIFY-PARITY` charter, every section the registry schema requires, with the measured wall times in Execution.
- Fallout: a new `[[test]]` target in `slicer-wasm-host/Cargo.toml` does not mark any guest stale — AGENTS.md §Guest WASM Staleness records that `[[test]]`/`[[bench]]` targets and `[dev-dependencies]` are stripped from the guest manifest fingerprint, and `slicer-wasm-host` appears in no guest's *normal* dependency closure — the four modules that name it (`tree-support-planner`, `traditional-support`, `traditional-support-planner`, `tree-support`) do so under `[dev-dependencies]`. `check-test-quality` scans the two new files (they live under a crate's `tests/`), so keep R3/R5 clear.
- Verify: `cargo xtask test --properties --property H-SIMPLIFY-PARITY --tier routine --seed 37 2>&1 | tee target/test-output.log`, then with `--tier extended`, then `mkdir -p target && cargo test -p slicer-wasm-host --features property_testing --test property_host_services -- simplify_polygon_parity_controls 2>&1 | tee target/test-output.log | tail -5`.
- Done when: both tiers pass through the registry lane, the control test passes, and the registry record is accepted by the parser (a rejected record fails the lane before any Cargo child is spawned).

## Step 7: Docs, then the closure run

- Objective: bring the two contract documents in line and prove the closure.
- Surface:
  - `docs/05_module_sdk.md` §Host Service Wrappers: the `simplify_polygon` sample already passes a positive tolerance (`0.05`) today — keep that literal — and the surrounding paragraph gains the branch rule plus the batch form's per-item tolerance.
  - `docs/03_wit_and_manifest.md` §`host-api.wit` `simplify-polygon` bullet: the argument is implemented, and the bullet names `slicer_core::polygon_ops::simplify_polygon_mm` as its owner.
- Fallout: none — both are prose edits with no generated region (`cargo xtask gen-config-docs --check` does not read them).
- Verify: the Docs impact greps in `packet.spec.md`, then the full Verification section in order, finishing with `cargo xtask test --summary --workspace`.
- Done when: every Verification line is green, including `cargo xtask build-guests --check` at exit `0` and the workspace closure run, and no fixture or G-code baseline moved (any that did is a finding to report, not to rebase — no in-tree module calls this service).
