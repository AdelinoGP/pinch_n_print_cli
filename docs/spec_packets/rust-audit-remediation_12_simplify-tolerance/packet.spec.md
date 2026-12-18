---
packet: rust-audit-remediation_12_simplify-tolerance
status: implemented
---

# Honour `simplify_polygon`'s tolerance with Douglas-Peucker

## Goal

Make `simplify_polygon` and `simplify_polygon_batch` honour `tolerance_mm` on all three paths — native SDK, WASM SDK arm, and the host WIT impl — by running Douglas-Peucker for `tolerance_mm > 0.0` and preserving today's exact collinear-drop for `tolerance_mm <= 0.0` (and `NaN`), with one shared owner in `slicer-core`.

## Why

`tolerance_mm` is a declared, marshalled, and completely unused parameter on both forms of the host service, in every implementation of it:

- `crates/slicer-sdk/src/host.rs::simplify_polygon` opens its native arm with `let _ = tolerance_mm;`, and its own doc comment says the parameter "is reserved for a future Douglas-Peucker variant; today it is ignored".
- `crates/slicer-wasm-host/src/host.rs`'s `Host::simplify_polygon` takes the argument as `_tolerance_mm` and returns `Ok(simplify_polygon_collinear(polygon))`. Its private helper `simplify_polygon_collinear` repeats the admission: "The WIT signature's `tolerance_mm` is reserved for future Douglas-Peucker support; this uses exact collinearity and ignores it."
- `Host::simplify_polygon_batch` drops it per item — `|r| simplify_polygon_collinear(r.polygon.clone())`.
- `crates/slicer-sdk/src/host_batch.rs::simplify_polygon_batch`'s native arm maps `crate::host::simplify_polygon`, so it inherits the ignore, and `SimplifyRequest::tolerance_mm`'s doc comment reads "Reserved; the current implementation uses exact collinearity."
- `modules/core-modules/tree-support-planner/src/lib.rs::douglas_peucker_open` exists *only* because of this gap, and its doc comment states the reason: "`host::simplify_polygon` ignores its `tolerance_mm` argument on both the wasm and the native path, so canonical's `expolygons_simplify` has to be implemented guest-side."

So a guest that asks the host to simplify a ring at 0.05 mm gets an exact-collinearity filter instead — near-collinear and near-duplicate vertices that the caller asked to be removed survive, and a caller that passes a *smaller* tolerance gets byte-identical output to one that passes a large one. The WIT comment on the batch block promises per-item parameters "so a caller whose deltas or operations vary does not have to fall back to a loop" (`crates/slicer-schema/wit/deps/common.wit`), which is exactly what an ignored per-item tolerance defeats.

This is one coherent slice because the whole defect is a single contract on one seam: the same branch rule, the same algorithm, and the same unit conversion must hold on three call paths and two forms. Splitting it would leave the paths disagreeing, which is the failure mode the existing cross-crate pin `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` was written to catch.

**Four grounded facts the census row does not record, all verified against live code while authoring:**

1. **The RDP this packet needs already exists in-tree, twice, and neither copy is reachable from the three paths.** `crates/slicer-core/src/polygon_ops.rs::expolygons_simplify` carries a private recursive `simplify_polygon` + `rdp`, but it runs an *open* polyline DP over `points[0..len-1]` rather than canonical's close-the-ring DP, and `rg 'expolygons_simplify'` shows **no callers outside its own unit test** — the census's "already implements RDP" is correct about existence and silent about reachability. The canonical-shaped copy is the guest's `douglas_peucker_open` + `simplify_ring`, which is the one that closes the ring, pops the duplicate, and clamps the point-to-segment projection. The shared owner therefore adopts the guest copy's shape, not the unreachable one.
2. **`simplify_polygon_batch` has no test at all today, on either side.** `rg 'SimplifyRequest'` resolves to `crates/slicer-sdk/src/host_batch.rs` and `crates/slicer-wasm-host/src/host.rs` only: no test file mentions the batch form, so the census's "batch paths" half is an untested surface, not just an ignored argument.
3. **The bridged arm is exercised end-to-end by exactly one caller, at tolerance `0.0`.** `crates/slicer-wasm-host/test-guests/sdk-host-bridge-guest/src/lib.rs` calls `host::simplify_polygon(&square.contour, 0.0)`, and `crates/slicer-runtime/tests/integration/host_bridge_roundtrip_tdd.rs::host_bridge_roundtrip` asserts `simplify_points=4`. Nothing in the tree crosses the WIT boundary with a positive tolerance.
4. **No production module calls the service.** `rg 'host::simplify_polygon' modules/` finds one hit: the doc comment above. The census verdict `LATENT API` is right, so this packet is expected to move **no** G-code and no fixture — and any fixture that does move is a finding, not a rebase.

Per `docs/specs/rust-audit-remediation-plan.md` §4 (`INC-06` row) this is a canonical-parity fix with **no `DEV` row**. The row `D-168-ARACHNE-SIMPLIFY-FALLBACKS-TIGHTER-THAN-CANONICAL` in `docs/DEVIATION_LOG.md` names a "simplify-parity packet" as its target close; that refers to arachne wall-simplification fallbacks (related to the archived `docs/spec_packets/_OLD/155-arachne-beading-simplify-parity.md`, which closed arachne G15/G20), **not** this host-service tolerance. This packet closes no deviation row and files none.

## Scope

- In:
  - One shared owner in `slicer-core::polygon_ops` for the mm-facing contract, the branch rule, the unit conversion, and the canonical ring Douglas-Peucker (also replacing the unreachable open-polyline RDP inside `expolygons_simplify`).
  - The native SDK arm of `crates/slicer-sdk/src/host.rs::simplify_polygon` delegating to that owner, and its inline collinear-drop copy deleted.
  - The host WIT impls `Host::simplify_polygon` and `Host::simplify_polygon_batch` delegating to that owner, and the private `simplify_polygon_collinear` copy deleted.
  - `simplify_polygon_batch` coverage on both sides, which does not exist today.
  - A bridged end-to-end probe at a positive tolerance in `sdk-host-bridge-guest` and its consumer assertion.
  - A drift pin between `tree-support-planner::simplify_ring` and the new shared owner, plus the corrected doc comment on `douglas_peucker_open`.
  - One registered property (`test-properties.toml`) plus its charter in `docs/testing/properties.md`.
- Out:
  - **`modules/core-modules/tree-support-planner/src/**` behaviour does not change.** `douglas_peucker_open` is *kept*, not retired; D5 records the evaluation the plan asks for, and the reasons behind it. Only its doc comment and a new drift-pin test land.
  - **`crates/slicer-wasm-host/src/host.rs::ir_simplify_polygon` is untouched.** It is an IR-level collinear helper with no tolerance parameter and is not part of `INC-06`'s location; wiring it is a helper-dedup question, not this contract.
  - `crates/slicer-wasm-host/src/marshal/leaf.rs` gains no converter. The two-direction polygon conversion happens inside the `simplify_polygon` impl body, because `marshal/leaf.rs` is a merge-collision hotspot shared with orca-gap packet 54 (`docs/specs/rust-audit-remediation-plan.md` §5).
  - No WIT change, so no WIT package version bump and no `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` fallout.
  - No new ADR and no ADR amendment: ADR-0033's four-layer bridge shape and ADR-0049's batch ordering / cost-model contract are both preserved exactly (D6).
  - No `DEV` row (`docs/DEVIATION_LOG.md` unchanged).
  - `slicer-core::polygon_ops::expolygons_simplify`'s *signature* and its mm-free units-tolerance contract are unchanged; only its internals move onto the shared ring RDP (D3).

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (status re-derived at planning time: `implemented`; re-check its `packet.spec.md` before dispatch — do not trust any status frozen here): the guest-freshness gate and the `check-literals` / `check-test-quality` gates must fail closed before this packet's `cargo xtask build-guests --check` and `cargo xtask test` runs can be trusted, and this packet's Step 6 measurement runs through the `cargo xtask test --properties` lane that packet hardens (`--summary-from`). No Rust code symbol is consumed: the dependency is gate behaviour, not an export. It had not landed when this packet was authored; it has since closed (remediation-plan ledger row 1), so the dependency is satisfied at planning time.

## Design notes

- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

### D1. One owner, and the exact branch rule

New public function, `slicer_core::polygon_ops::simplify_polygon_mm(&Polygon, f32) -> Polygon`, owns the entire contract:

| `tolerance_mm` | Behaviour |
|---|---|
| `> 0.0` (finite or `+inf`) | Canonical `Polygon::simplify`: close the ring, Douglas-Peucker the closed ring as an open polyline, drop the duplicated closing vertex. |
| `0.0`, negative, `NaN`, `-inf` | Exact collinear-drop, byte-identical to today's copies. |
| `+inf` in particular | Takes the RDP branch with an infinite epsilon, which retires every interior vertex (legitimate: nothing is further than infinity). May return fewer than three vertices; callers already filter those. |
| input `len() < 3` | Returned unchanged, on both branches. |

The branch is the literal expression `if tolerance_mm > 0.0 { .. } else { .. }`, so `NaN` falls to the collinear arm without a separate `is_nan` check — a total function with no unreachable arm. `+inf` is deliberately *not* special-cased: forcing it to the collinear arm would be a second rule for no caller's benefit, and RDP's collapse to the ring's start vertex is the arithmetically correct answer for an infinite tolerance.

Why one owner rather than "implement RDP three times":

- Three copies is what produced this defect. Today's two collinear-drop spellings differ in one load-bearing detail — the SDK copy multiplies cross products in `i128`, the host copy in `i64` — so the copies are not even equivalent at plate-scale coordinates (D7, AC-N2).
- The property in §4.1 asserts the native SDK and the WASM host *agree*. Sharing the implementation makes agreement structural and leaves the property to guard the marshal round trip, the batch/singular relation, and the algebra; duplicating the algorithm instead makes the property the only thing standing between two hand-written DP loops.
- `slicer_core::polygon_ops` is the sanctioned home: it is explicitly **not** gated behind `host-algos` (ADR-0049's Context records that `clipper2-rust` compiles to wasm32 and `polygon_ops` is the ungated polygon math), so both the native SDK arm and the host crate can call it, and `crates/slicer-sdk/Cargo.toml` already depends on `slicer-core` unconditionally with `host-algos` added only for non-`wasm32` targets.

### D2. The RDP shape: adopt the guest copy, not the unreachable core copy

`crates/slicer-core/src/polygon_ops.rs`'s existing private `simplify_polygon` + `rdp` are replaced by the canonical shape that `tree-support-planner` already ships:

- **Close the ring before simplifying.** Push `points[0]`, DP the closed polyline, then pop the duplicate. The existing core copy instead runs DP over `0..len-1`, treating the last vertex as the terminus of an open polyline and never considering the closing edge — a different answer for any ring whose first and last vertices are not the extreme pair.
- **Keep `[0]` and `[len-1]` unconditionally.** Consequence, and an invariant this packet pins: the output's first vertex is the input's first vertex, and the output is a subsequence of the input in input order. Canonical `Polygon::simplify` has the same property, so there is no start-vertex lottery to reconcile between the host and a guest.
- **Measure point-to-*segment* distance with the projection clamped to `[0, 1]`**, falling back to point distance when the segment is degenerate. This is what `douglas_peucker_open`'s comment records as matching Slic3r's `MultiPoint::douglas_peucker`; the core copy's unclamped infinite-line formula differs for points beyond a segment's ends, and it matters here because ring-closing DP starts from a *degenerate* segment (`p0 → p0`) whose length is zero.
- **Explicit stack, not recursion.** `slicer-core::polygon_ops` is linked into every guest (`crates/slicer-sdk/Cargo.toml` depends on `slicer-core` unconditionally), and `douglas_peucker_open`'s comment records why the guest copy is iterative: "the guest has a small wasm stack and a deeply-sampled contour would otherwise risk it". A recursive helper in an ungated module would carry that hazard into every guest that calls `polygon_ops`.

The result is one function whose output for a given ring and positive tolerance is vertex-for-vertex identical to `tree-support-planner::simplify_ring`'s, which is why D5 can pin the two against each other instead of trusting them.

### D3. What moves inside `expolygons_simplify`

`expolygons_simplify(polygons: &[ExPolygon], tolerance: f64) -> Vec<ExPolygon>` keeps its signature, its units tolerance, and its `&[ExPolygon]` shape. Its internals change in exactly one way: the private ring RDP it calls becomes the shared ring RDP of D2, so it inherits ring-closing (canonical) semantics.

That is a **behaviour change to an unreachable API**. `expolygons_simplify`'s only reference is its own unit test `expolygons_simplify_preserves_square`, which asserts `points.len() >= 4` and stays green. No other crate, module, test or bench calls it (`rg 'expolygons_simplify'` resolves to `crates/slicer-core/src/polygon_ops.rs` and two comment hits elsewhere). The alternative — leaving the open-polyline copy in place beside the new ring RDP — would put two DP implementations in one module and make "which one is canonical" a reader question, which is precisely the duplication `INC-06` is about.

`simplify_polygon_mm` is a *thin dispatcher* over the same ring RDP: it owns the branch rule and the mm→units conversion; `expolygons_simplify` owns the ExPolygon fan-out and the ring-collapse filter. Neither duplicates the other.

### D4. The tolerance conversion, and why it is not `mm_to_units`

`epsilon_units = f64::from(tolerance_mm) * slicer_ir::UNITS_PER_MM`, computed in `f64`, **not** `mm_to_units(tolerance_mm) as f64`. `UNITS_PER_MM` (`crates/slicer-ir/src/slice_ir.rs`) is already an `f64`, so the multiply is exact and needs no cast.

`mm_to_units` rounds to the integer grid (`docs/08_coordinate_system.md` §Conversion & Determinism). Rounding a tolerance has two failures, and only the first is obvious:

- `0.00005 mm` (exactly half a unit) rounds to `1` unit, so a vertex **one unit** off a chord is dropped when the caller asked for it to be kept (`1.0 > 1.0` is false, where the unrounded epsilon `0.5` keeps it). AC-3 pins exactly that case, and it is the one a quantising implementation cannot pass.
- A tolerance that rounds *down* to zero — anything below half a unit in the other direction, and `0.0`-adjacent inputs in a truncating variant — turns the epsilon into zero, at which point DP keeps every vertex that is not exactly on a chord.

A tolerance below the coordinate resolution is legal input; quantising it is a silent contract change, and the resolution argument runs the other way — an epsilon *finer* than the grid is the only way DP can express "remove nothing that is representable". Ring coordinates are never converted: they stay `i64` units end to end (`docs/08_coordinate_system.md` §The Rule), so only the tolerance crosses a float boundary.

The conversion lives in the shared owner, once, so the native SDK arm and the host impl cannot disagree about it.

### D5. `tree-support-planner::douglas_peucker_open`: kept, evaluated, pinned

The plan's per-packet note asks for an evaluation, and §4 makes retirement optional and perf-gated. The evaluation, against the tree:

- **What it costs to keep.** One private guest function plus one `simplify_ring` wrapper. Its only non-test caller is `simplify_ring`, which is called by the guest's own `expolygons_simplify` for each contour and hole.
- **What retiring would cost.** `simplify_ring` would call `slicer_sdk::host::simplify_polygon` — **one WIT crossing per ring**. This module is the hottest item in prepass: ADR-0049's measurement of a 0.1 mm benchy recorded `com.core.support-planner` at 11.1 s of a 46.4 s slice and 603 `offset_polygons` calls at ~7 ms each inside it. Replacing an in-guest loop with per-ring marshalling in that path is a performance change with an unmeasured sign, and this is a correctness packet.
- **Two details make it a partial move anyway.** (a) The guest's `expolygons_simplify` filters rings that collapse below three vertices (`filter_map` over `contour.points.len() < 3`) — a `simplify-polygon` call cannot express that, so the guest would keep `simplify_ring` and its filter and only the inner DP would move. (b) The guest works in `i64` units while the service takes `f32` mm, so the tolerance would round-trip units → mm → units on every ring; D4 rejects exactly that quantisation for the same reason.
- **Decision.** Keep `douglas_peucker_open`. Correct its doc comment (it currently justifies the guest copy by the defect this packet removes — leaving it would publish a false statement about the host service), and add a drift pin (AC-12) so the retained copy cannot silently diverge from the shared owner.

Retiring it is the **Whether to wire `tree-support-planner` onto the host service** open question: a measured perf decision, not a correctness one.

### D6. What does not change: the WIT and batch contracts

No WIT file changes. `simplify-polygon: func(polygon: polygon, tolerance-mm: f32) -> polygon` and the `simplify-request` / `simplify-polygon-batch` pair in `crates/slicer-schema/wit/deps/common.wit` keep their signatures, so there is no package version to bump, no `slicer:common` world drift, and no guest-WIT regeneration beyond the ordinary guest rebuild the `slicer-core` edit forces.

ADR-0049's batch contract is preserved verbatim:

- Results stay in **input order** (`crate::batch::map_batch`'s indexed `par_iter().map(..).collect()`), and `simplify_polygon_batch`'s estimated-work unit stays `r.polygon.points.len() as u64` — the vertex count of the item, unchanged by simplification because the cost is measured on the input.
- Only the *algorithm* behind each item must be thread-safe. `simplify_polygon_mm` is a pure function of its arguments with no interior mutability, no statics and no allocation shared across threads.
- The SDK batch arm's native/serial fallback (`requests.iter().map(..)`) and its wasm arm (`svc::simplify_polygon_batch`) both keep their shape; only the item function changes.
- `BatchMode`/`FANOUT_WORK_THRESHOLD` are untouched, and no criterion asserts on which mode a batch ran in.

Two other ADRs name this seam, and neither constrains the change: `docs/adr/0053-overhang-emission-time-speed-sections.md` cites `simplify-polygon` / `simplify-polygon-batch` only inside the fifteen-function `host-services` inventory it uses as evidence for an unrelated overhang decision, and its requirement — that the inventory stay accurate — keeps holding because no signature moves; `docs/adr/0064-existing-tests-retire-if-unjustified.md` is why AC-5's pre-existing tests are kept with bodies intact and only their now-false comments rewritten, rather than retired.

### D7. Numeric hardening that comes free with the move

Two overflow hazards disappear as a side effect of deleting the host copy, and both are pinned rather than assumed:

- The host's `simplify_polygon_collinear` computes `(b.x - a.x) * (c.y - a.y)` in `i64`, which overflows for coordinates near the `i64` range; the SDK copy already uses `i128` but still subtracts in `i64` first. The shared owner converts to `i128` **before** subtracting.
- The DP distance computation converts each coordinate to `f64` before subtracting, so `b.x - a.x` cannot overflow `i64` either.

These are not new scope: they are what "preserve collinear-drop exactly" means when the preserved behaviour is being moved into a function every guest links. AC-N2 pins both at `i64::MAX` / `i64::MIN` neighbours.

### D8. Where each proof lives, and why

| Behaviour | Binary | Why there |
|---|---|---|
| Branch rule, DP algebra, conversion, degeneracy | `slicer-core` `--lib` (`polygon_ops::tests`) | The owner's own unit tests; `polygon_ops`' `#[cfg(test)] mod tests` is ungated, so `--lib` compiles it. `--features host-algos` is added anyway, per AGENTS.md §Test Discipline. |
| Native SDK arm (singular and batch) | `slicer-sdk` `--test host_wrappers_tdd` (`required-features = ["test"]`) | The existing home of both `simplify_polygon` tests; the batch wrapper has no home yet, so it lands beside them. |
| Host WIT impl (singular and batch) | `slicer-wasm-host` `--test contract` → `host_services_tdd` | Aggregated binary that already imports `hs` and drives trait methods directly (`object_bounds_fails_with_diagnostic_when_mesh_not_wired` shows the `HostExecutionContextBuilder` + `hs::Host::…` pattern). |
| Cross-crate agreement | `slicer-wasm-host` `--lib` (`host::tests`) | `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` already lives in that inline module and already reaches both crates through the `slicer_sdk` dev-dependency. |
| Bridge round trip | `slicer-runtime` `--test integration` → `host_bridge_roundtrip` | The only test that instantiates the real guest component and crosses WIT. |
| Guest-copy drift | `tree-support-planner` `--lib` | Module-private `simplify_ring`; inline `mod tests` is the only place it is reachable, and the crate depends on `slicer-core`, so it can call the shared owner. |
| Registered property + control | `slicer-wasm-host` `--test property_host_services` (new, `required-features = ["property_testing"]`) | Needs both the native SDK wrapper and the host impl in one process — only `slicer-wasm-host` has both. A new target rather than `property_prepass`, whose charter set is scoped to pre-pass reasoning and whose doc comment names it as such. |

No criterion uses `cargo test --workspace`; the single workspace run lives in Verification, as the closure gate.

### D9. Test-discipline constraints the implementation must respect

- Every `cargo test` invocation tees to `target/test-output.log` (AGENTS.md §Test Discipline); each criterion below spells the full pipeline out.
- `check-test-quality` scans `crates/*/tests/`, `crates/*/src/` whole-file, and `modules/core-modules/<module>/`. New fixtures obey `docs/22_test_quality.md`: no self-referential oracles (the RDP expectations are literal point lists, not a second DP run), no success-only `is_empty()`/`is_some()` bodies, and no `#[test]` fn with a fixture-lookup `return` (R3).
- `check-literals` scans test code for struct literals of watched types. `slicer_ir::Polygon`/`Point2` and the WIT `Polygon`/`Point2` are small (`< 5` named fields) and are not on the watchlist; if `cargo xtask check-literals` disagrees, add `// exhaustive:` waivers with a reason, never a `..` rest.
- The bridged probe edits `crates/slicer-wasm-host/test-guests/sdk-host-bridge-guest/src/**`, which is inside the guest fingerprint: `build-guests --check` must be re-run and the stale artifact rebuilt **before** `host_bridge_roundtrip` is trusted.
- The property needs measured profiles before its registry record is accepted (`docs/testing/properties.md` §Measured profiles); the implementation measures on Windows and records the wall times in the charter's Execution section rather than inventing them.

## Acceptance criteria

- **AC-1** `slicer_core::polygon_ops::simplify_polygon_mm` removes a vertex that lies inside the tolerance and keeps one outside it, with the exact surviving point list asserted. On the ring `[(0,0), (50_000,200), (100_000,0), (100_000,100_000), (0,100_000)]` — a 200-unit (0.02 mm) bump above the bottom edge — `simplify_polygon_mm(&ring, 0.05)` returns exactly `[(0,0), (100_000,0), (100_000,100_000), (0,100_000)]` (the `(50_000,200)` bump is gone), while `simplify_polygon_mm(&ring, 0.001)` returns all five input vertices in input order (a 10-unit epsilon cannot retire a 200-unit bump). `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_drops_a_bump_within_tolerance 2>&1 | tee target/test-output.log | tail -5`
- **AC-2** A non-positive or `NaN` tolerance is the exact collinear drop, unchanged from the pre-packet behaviour. For the ring `[(0,0), (50_000,0), (100_000,0), (100_000,100_000), (0,100_000)]` — whose only removable vertex is collinear — `simplify_polygon_mm` returns exactly `[(0,0), (100_000,0), (100_000,100_000), (0,100_000)]` for **each** of `0.0`, `-1.0` and `f32::NAN`, and the three results are equal to one another. A ring with a non-collinear bump that is nevertheless inside a coarser tolerance — `[(0,0), (50_000,900), (100_000,0), (100_000,100_000), (0,100_000)]`, the bump 900 units (0.09 mm) above the bottom edge midpoint — is returned with all five vertices at `0.0` and loses the bump (four vertices) at `0.2`. `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_non_positive_tolerance_is_the_collinear_drop 2>&1 | tee target/test-output.log | tail -5`
- **AC-3** The tolerance is converted in `f64` and never quantised onto the integer grid. On `[(0,0), (50_000,1), (100_000,0), (100_000,100_000), (0,100_000)]` — one interior vertex exactly **1 unit** (0.0001 mm) off the chord between its neighbours — all five vertices are returned at `tolerance_mm = 0.00005` (epsilon 0.5 units, `1.0 > 0.5`), and loses that vertex at `tolerance_mm = 0.0002` (epsilon 2 units, `1.0 > 2.0` is false). A `mm_to_units`-based implementation rounds 0.5 units to 1 and drops the vertex in the first half, so the two halves discriminate the conversion. `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_sub_unit_tolerance_is_not_quantised 2>&1 | tee target/test-output.log | tail -5`
- **AC-4** The start vertex and the input order are preserved. For a 12-vertex ring whose simplification at `0.1` removes at least three vertices, the output's first point equals the input's first point, the output is a subsequence of the input with no repeated point, and `polygon_ops::expolygons_simplify` on the same contour yields the same point list (so the ExPolygon fan-out and the singular entry point cannot disagree). `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_preserves_the_start_vertex_and_input_order 2>&1 | tee target/test-output.log | tail -5`
- **AC-5** The native SDK arm honours a positive tolerance, and the pre-existing `<= 0.0` behaviour is unchanged. `slicer_sdk::host::simplify_polygon` on the AC-1 ring returns the four-corner ring at `0.05` and all five vertices at `0.0`; `simplify_polygon_drops_collinear_vertices` and `simplify_polygon_short_input_returned_as_is` remain green with their bodies unchanged (only their KEEP-review comments may be edited, and they must no longer say the tolerance is reserved). `mkdir -p target && cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- simplify_polygon 2>&1 | tee target/test-output.log | tail -5`
- **AC-6** The native SDK batch arm honours each item's own tolerance and returns results in input order. One `slicer_sdk::host_batch::simplify_polygon_batch` call with three `SimplifyRequest`s over the AC-1 ring at tolerances `0.05`, `0.0` and `0.001` returns `[4, 5, 5]` vertices in that order, and each element equals the corresponding `slicer_sdk::host::simplify_polygon` result on the same ring and tolerance. This is `simplify_polygon_batch`'s first test on either side of the boundary. `mkdir -p target && cargo test -p slicer-sdk --features test --test host_wrappers_tdd -- simplify_polygon_batch 2>&1 | tee target/test-output.log | tail -5`
- **AC-7** The host WIT impl honours a positive tolerance, driven through the trait object rather than a private helper. `hs::Host::simplify_polygon(&mut ctx, polygon, 0.05)` on the AC-1 ring returns the four-corner ring, `…, 0.0` returns all five vertices, and `…, 0.001` returns five — asserted on `hs::Polygon` / `slicer_wasm_host::host::Point2` (imported as `WitPoint2` in `host_services_tdd.rs`) values so the assertion covers the WIT types the guest actually receives. `mkdir -p target && cargo test -p slicer-wasm-host --test contract -- host_simplify_polygon_honours_a_positive_tolerance 2>&1 | tee target/test-output.log | tail -5`
- **AC-8** The host WIT batch impl honours each item's own tolerance and preserves input order. `hs::Host::simplify_polygon_batch(&mut ctx, requests)` with the same three tolerances in the same order returns `[4, 5, 5]` vertices positionally, one result per request. `mkdir -p target && cargo test -p slicer-wasm-host --test contract -- host_simplify_polygon_batch_honours_each_items_tolerance 2>&1 | tee target/test-output.log | tail -5`
- **AC-9** `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` still exists by that name, still pins only the `<= 0.0` contract, and now calls the **host trait impl** (`hs::Host::simplify_polygon` through a `HostExecutionContextBuilder` context) instead of the deleted private `simplify_polygon_collinear`. Its five existing cases and its literal primary expectation `[(0,0), (100_000,0), (100_000,100_000), (0,100_000)]` are unchanged, so the rewiring cannot also move the expected values. `mkdir -p target && cargo test -p slicer-wasm-host --lib -- sdk_native_simplify_polygon_matches_wasm_host_collinear_drop 2>&1 | tee target/test-output.log | tail -5`
- **AC-10** A second, positive-tolerance cross-crate pin asserts native SDK and host agreement on a fixed ring table × tolerance table, including a ring that simplifies to fewer than three vertices. `sdk_native_simplify_polygon_matches_wasm_host_rdp` compares `slicer_sdk::host::simplify_polygon` against `hs::Host::simplify_polygon` for at least four rings (bump ring, densified square, spiral, collapsing ring) at tolerances `0.00005`, `0.001`, `0.05` and `1.0`, asserting full vertex-list equality with the case label in the message, plus one literal expected output per ring so the pin is not merely "two implementations agree". `mkdir -p target && cargo test -p slicer-wasm-host --lib -- sdk_native_simplify_polygon_matches_wasm_host_rdp 2>&1 | tee target/test-output.log | tail -5`
- **AC-11** The tolerance survives the real WIT boundary. `crates/slicer-wasm-host/test-guests/sdk-host-bridge-guest/src/lib.rs` also calls `host::simplify_polygon` on the AC-1 ring at `0.05` and emits `simplify_rdp_points={}` beside the existing `simplify_points={}`, and `crates/slicer-runtime/tests/integration/host_bridge_roundtrip_tdd.rs::host_bridge_roundtrip` asserts both: `simplify_points=4` (the existing `0.0` probe, unchanged) and `simplify_rdp_points=4` where the same ring at the same tolerance passed to a collinear-only implementation would report 5. Guest artifacts are rebuilt before this is trusted: `cargo xtask build-guests --check; echo "exit=$?"` must print `exit=0`. `mkdir -p target && cargo test -p slicer-runtime --test integration -- host_bridge_roundtrip 2>&1 | tee target/test-output.log | tail -5`
- **AC-12** The retained guest DP cannot silently diverge from the shared owner. A `tree-support-planner` unit test asserts `simplify_ring(ring, tolerance_units)` equals `slicer_core::polygon_ops::simplify_polygon_mm(ring, mm)` for a table of at least four rings at `0.01`, `0.05` and `0.2` mm, on a 1000-unit coordinate lattice with every vertex distance an integer number of units **away from** the tolerance value (no ties), and it names the mismatch per case. The same test asserts the copy is still wired: `simplify_ring` is reached from `expolygons_simplify` on a two-ring input. `mkdir -p target && cargo test -p tree-support-planner --lib -- simplify_ring_matches_slicer_core_simplify_polygon_mm 2>&1 | tee target/test-output.log | tail -5`
- **AC-13** Property `H-SIMPLIFY-PARITY` is registered and green in both tiers through the registry lane. `test-properties.toml` carries a record with `id = "H-SIMPLIFY-PARITY"`, `package = "slicer-wasm-host"`, `target_kind = "test"`, `target_name = "property_host_services"`, `test_name = "proptest_simplify_polygon_parity"`, `production_symbol = "slicer_core::polygon_ops::simplify_polygon_mm"`, `production_path = "crates/slicer-core/src/polygon_ops.rs"`, `features = ["slicer-wasm-host/property_testing"]`, `requires_host_algos = true`, `requires_scad = false`, `generator_version = 1`, `charter = "docs/testing/properties.md#h-simplify-parity"`, and both a `routine` and an `extended` profile with measured wall times recorded in the charter; `docs/testing/properties.md` gains the `## H-SIMPLIFY-PARITY` section. `production_symbol` names the shared owner because that is where the branch rule and the DP algebra the property tests live, while the charter's Owner section names the two call paths it drives (`slicer_sdk::host::{simplify_polygon, simplify_polygon_batch}` and `hs::Host::{simplify_polygon, simplify_polygon_batch}`); pointing a record's `production_symbol` at another crate is established practice (`H-RUNTIME-DISPATCH` does it). `cargo xtask test --properties --property H-SIMPLIFY-PARITY --tier routine --seed 37 2>&1 | tee target/test-output.log | tail -5` and the same with `--tier extended`. The property asserts, per case: the native SDK and the host WIT impl return byte-equal results from `simplify_polygon`, and byte-equal results from `simplify_polygon_batch`; every batch result equals the singular result for its own item, positionally; `tolerance_mm <= 0.0` (including `NaN`) is exactly the collinear drop; `tolerance_mm > 0.0` puts every input vertex within `tolerance_mm` + 1 unit of the output ring, and the output is a subsequence of the input starting at the input's first vertex.
- **AC-N1** An extreme tolerance cannot panic, loop, or grow the ring. For the AC-1 ring, `simplify_polygon_mm` at `f32::INFINITY` returns a ring no longer than the input and no panic; at `f32::MAX` it returns at most the input length; and for `tolerance_mm ∈ {0.0, -0.0, f32::NAN, f32::NEG_INFINITY, f32::MIN, f32::MIN_POSITIVE, 1.0e30}` the returned length never exceeds the input length. `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_extreme_tolerances_never_grow_the_ring 2>&1 | tee target/test-output.log | tail -5`
- **AC-N2** Degenerate and plate-extreme inputs are handled without panicking and without overflow. For each of a 0-, 1-, 2- and 3-vertex ring, a ring of identical points, and a 3-vertex ring at `i64::MAX` / `i64::MIN` neighbours, `simplify_polygon_mm` at `0.0` and at `0.2` returns without panic; the `0.0` result for the `i64`-extreme ring equals the exact-collinear-drop result (which is the input, since none of the three is collinear), proving the cross product ran in `i128` and the distance subtraction in `f64` rather than wrapping in `i64`. `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_degenerate_and_extreme_inputs 2>&1 | tee target/test-output.log | tail -5`
- **AC-N3** The positive branch never invents a vertex. Across a fixed table of six rings at three tolerances, every output vertex is present in the input and the output preserves input order — asserted as a set-membership and monotonic-index check, not by re-running an oracle DP. This is the criterion that fails if a future change re-orthogonalises or offsets the simplified ring. `mkdir -p target && cargo test -p slicer-core --features host-algos --lib -- polygon_ops::tests::simplify_polygon_mm_never_invents_a_vertex 2>&1 | tee target/test-output.log | tail -5`
- **AC-N4** The property's oracle rejects a wrong implementation, so AC-13 cannot be a green that proves nothing. `simplify_polygon_parity_controls_reject_wrong_branches` runs the same model functions AC-13's oracle uses against three deliberate mutants — (a) collinear-drop applied at a positive tolerance, (b) DP with the unclamped infinite-line distance, (c) a batch that returns results in reverse order — and asserts the model reports a mismatch for each, on at least one case of its own fixed table. A model that accepts a mutant fails this test. `mkdir -p target && cargo test -p slicer-wasm-host --features property_testing --test property_host_services -- simplify_polygon_parity_controls 2>&1 | tee target/test-output.log | tail -5`

## Verification

Run each `cargo test` line as `mkdir -p target && <line>`. A run counts only with a non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-core --features host-algos --lib 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-sdk --features test --test host_wrappers_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract -- host_simplify 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --lib -- sdk_native_simplify_polygon 2>&1 | tee target/test-output.log`
- `cargo test -p tree-support-planner --lib -- simplify_ring 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check; echo "exit=$?"` — must be `0` (exit `3` is an infrastructure error, not freshness)
- `cargo xtask test --properties --property H-SIMPLIFY-PARITY --tier routine --seed 37 2>&1 | tee target/test-output.log`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask test --summary --workspace` — the packet's one closure run. Justified: `slicer-core`'s `polygon_ops` is linked into every guest and `slicer-sdk` changes on the native and wasm arms, so the closure is "every guest and every crate that links the owner still behaves", which no narrower command proves. Run it only after every line above is green.

## Docs impact

- `docs/05_module_sdk.md` §Host Service Wrappers: the `simplify_polygon` sample and the sentence listing the bridged wrappers gain the tolerance contract — Douglas-Peucker when the tolerance is positive, exact collinear drop when it is zero, negative or `NaN`, and the same rule per item in the batch form. Check: `rg -q 'Douglas-Peucker' docs/05_module_sdk.md && rg -q 'simplify_polygon_batch' docs/05_module_sdk.md`
- `docs/03_wit_and_manifest.md` §`host-api.wit` `simplify-polygon` bullet: the argument is no longer reserved; state the branch rule and that it is now implemented in `slicer_core::polygon_ops`. Check: `rg -q 'simplify-polygon' docs/03_wit_and_manifest.md && rg -q 'simplify_polygon_mm' docs/03_wit_and_manifest.md`
- `docs/testing/properties.md`: new `## H-SIMPLIFY-PARITY` charter with the sections the registry schema requires (stable property ID, Owner, Contract, Domain, Strategy, Oracle, Tolerance, Shrinking, Execution with measured wall times, Failure record, Acceptance), placed beside the other `H-` charters. Check: `rg -q '^## H-SIMPLIFY-PARITY' docs/testing/properties.md`
- `test-properties.toml`: the `H-SIMPLIFY-PARITY` record with its registry keys, both profiles and its charter anchor. Check: `rg -q 'H-SIMPLIFY-PARITY' test-properties.toml`
- `docs/DEVIATION_LOG.md`: **no edit**. This is not an OrcaSlicer deviation (`docs/specs/rust-audit-remediation-plan.md` §4), and `D-168-ARACHNE-SIMPLIFY-FALLBACKS-TIGHTER-THAN-CANONICAL`'s "simplify-parity packet" target close points at `docs/spec_packets/_OLD/155-arachne-beading-simplify-parity.md`, not here. Check: `rg -c 'simplify_polygon' docs/DEVIATION_LOG.md` is unchanged from the pre-packet count.

No ADR is added or amended: ADR-0033's four-layer bridge shape (WIT func → host impl delegating to the native crate → `cfg`-split SDK wrapper → guest calls the wrapper) and ADR-0049's batch contract are both preserved, and `simplify_polygon` is not `host-algos`-gated in either direction, so no new ADR-0033 instance is being created. `crates/slicer-sdk/src/host.rs`'s module doc, `SimplifyRequest::tolerance_mm`'s doc, `douglas_peucker_open`'s doc and the KEEP-review comments in `crates/slicer-sdk/tests/host_wrappers_tdd.rs` / `crates/slicer-core/src/polygon_ops.rs` are code comments, edited in the steps that change their subject.

## Open questions

- `[FWD]` **Measured property profiles.** Step 6 records the `routine` and `extended` wall times on the Windows development machine into the charter's Execution section, following the launcher pattern in `docs/testing/properties.md` §Measured profiles. The registry's profile keys are fixed by this packet (both tiers, `in_process`, chacha, `timeout_ms = 0`, zero rejection budgets, bounds `max_vertices = 32`, `max_abs_units = 200000`, `max_batch_items = 8`); only the measured durations are filled in from the run.
- `[FWD]` **Whether to wire `tree-support-planner` onto the host service.** D5 keeps `douglas_peucker_open` for this packet. Retiring it later is a measured perf decision (per-ring WIT crossings inside prepass's hottest item, against an `f32` mm tolerance round trip), so it needs its own A/B rather than a correctness packet's judgement.
- `[FWD]` **Whether `crates/slicer-wasm-host/src/host.rs::ir_simplify_polygon` should gain the tolerance branch.** It is an IR-level collinear helper outside `INC-06`'s location and has no tolerance parameter; folding it onto `simplify_polygon_mm` belongs with the helper-dedup work that owns the duplicated-helper inventory.

## Deviations

Recorded by the Swarm Planner during the pre-dispatch sanity-check against the live tree (branch `pkt/12-simplify-tolerance`, clean working tree). Every cited symbol, file, test binary, and prerequisite resolved; every acceptance criterion is drivable by its named test binary; negative cases exist for the enforcement change (AC-2, AC-N1..AC-N4). No fix changed scope. Ledger facts below were re-derived at planning time, not quoted.

1. **Stale dependency status (frozen ledger fact).** `Depends on` froze `rust-audit-remediation_01_ci-gate-fail-closed` as `draft`. Re-derived: its `packet.spec.md` reads `status: implemented` and the remediation-plan ledger records its closing row, so the gate-hardening dependency is already satisfied and implementation need not wait. The section now instructs re-checking the status before dispatch instead of trusting a frozen value.
2. **Stale neighbour note (frozen ledger fact).** `implementation-plan.md` presented packets 08 and 10 as two pending rebase partners. Re-derived: packet 10 (`transform-and-coord-ssot`) is already merged into this branch — `result_width_mm` is present in `crates/slicer-sdk/src/host_batch.rs` and `slicer_ir::UNITS_PER_MM` remains the `f64` factor owner in `crates/slicer-ir/src/slice_ir.rs` — so no rebase against it is needed; packet 08 was still `draft` at planning time and remains the only pending neighbour. The plan text was corrected.
3. **Stale `docs/05_module_sdk.md` sample description.** `implementation-plan.md` Step 7 said the `simplify_polygon` sample "gains a positive tolerance"; the live sample already passes `0.05` (§Host Service Wrappers). Step 7 now keeps that literal and scopes the edit to the surrounding prose (branch rule plus per-item batch tolerance), which is what the Docs impact section already required. No scope change.
