# Rust Audit Remediation Plan

**Status:** planned (no packet generated yet).
**Prepared:** 2026-12-11 from two Savant full-repository audits, each independently
re-validated against the tree, plus an exhaustive read of `modules/core-modules/**`
and `xtask/`, and a follow-up critical review of the plan and decisions against the
live tree. The working reports under `target/audit_bundles/` are gitignored and
perishable; this file and its census are the evidence home.
**Census:** `docs/specs/rust-audit-remediation-census.json` (one row per finding:
`id`, `source`, `verdict`, `location`, `summary`, `disposition`, `packet`,
`gcode_parity_risk`, `overlap_or_note`).
**Companion programs:** `docs/specs/orca-feature-gap/map.md` (shared hotspots, §5),
`docs/specs/test-quality-remediation-plan.md` (pinned rulings, §5),
`docs/specs/proptest-openrscad-adoption.md` (property charters, §5).

---

## 1. Program goal and non-negotiables

Every finding in the census reaches one of four mutually exclusive dispositions:

- **`FIX`** — production or gate behaviour change; lands in exactly one queued
  packet with a failing-first test.
- **`TEST_OR_DOC`** — production behaviour stays unchanged; lands in exactly one
  queued packet to add a pin test, differential property test, or normative doc.
- **`KEEP`** — intentional or by-design behaviour with recorded evidence; no packet
  (`packet: null`).
- **`DEFER`** — owned by an explicit external ticket or packet; no packet
  (`packet: null`).

Non-negotiables, inherited from `AGENTS.md` and binding on every packet:

- **Canonical parity decides.** Any fix with `gcode_parity_risk: true` first
  establishes canonical OrcaSlicer behaviour (cite file + function, never line
  numbers). The packet then fixes to canonical, or keeps the behaviour and adds a
  `docs/DEVIATION_LOG.md` row. Fixture changes to canonical-correct output land in
  the **same packet** as the fix. Never loosen a tolerance or weaken a parity
  assertion to get green.
- **Failing-first tests, with targeted `test-properties.toml` registration.** Every
  `FIX` begins with a failing-first unit or integration test complying with
  `docs/22_test_quality.md` (no self-referential oracles, no success-only
  assertions). Findings whose defect class genuinely calls for randomized or
  differential coverage (mapped explicitly in §4.1) additionally register or widen
  a property in `test-properties.toml` under its owner `property_testing` feature,
  with a charter anchor and measured Windows profiles per `docs/testing/properties.md`.
- **Preflight-verify self-validated rows.** Rows from `V2`, `M1`, `M2`, and `M3`
  were validated only by the agent that found them (this audit already caught
  `MR-018` as a false positive). Every packet containing those rows must re-read
  the cited live code at authoring/preflight time before locking acceptance
  criteria.
- **Unreachable triggers are still fixed.** A PARTIAL finding whose trigger is
  unreachable from `pnp_cli` today but reachable for SDK or community-module
  callers is fixed as hardening at the boundary (typed error, `total_cmp`, checked
  arithmetic, drop guard). Unreachability is not a `KEEP` reason.
- **Re-derive before acting.** Census `location` values are symbols, not line pins.
  Ledger facts (DEV ids, packet numbers, open/closed ticket status) are re-derived
  at use.
- **Feature-correct and freshness-gated runs.** `slicer-core` arachne and
  geometry targets need `--features host-algos`. Packets that touch guest modules
  run `cargo xtask build-guests --check` (exit code, not grep) and rebuild before
  attributing failures.

## 2. Sources and validation summary

| Source tag | Scope | Validation |
|---|---|---|
| `A1` | Full read of `crates/*/src` (16 crates) | 66 claims re-validated: 56 CONFIRMED (incl. `BUG-01` upgraded on live-code recheck), 9 PARTIAL, 1 INTENTIONAL, 0 REFUTED |
| `A2` | Cross-module spot audit | 16 claims re-validated: 9 CONFIRMED, 7 PARTIAL |
| `V2` | Targeted `modules/core-modules` sweep during re-validation | 7 findings (`M-###`), re-verify at preflight |
| `M1` | Exhaustive read of `modules/core-modules/**/src`, pass 1 | 26 findings (`MX-###`), self-validated; re-verify at preflight |
| `M2` | Remainder: tree-support-planner `organic/`, `wipe-tower`, part of `xtask` | 12 findings (`MR-001..012`), self-validated; re-verify at preflight |
| `M3` | `xtask` remainder, read during parity triage | 6 findings (`MR-013..018`), self-validated; `MR-018` reclassified `INTENTIONAL` / `KEEP` on live-code audit |

Census totals and per-packet counts are derivable from the JSON. Do not freeze them
into packets.

**Corrections made during re-validation and plan audit** (recorded in the census):
`BUG-01` is confirmed unsound in safe Rust (`PostpassStageRunner::run_gcode_postprocess`
and `run_text_postprocess` are `pub` `&self` methods calling `.borrow_mut()` on four
`RefCell` fields behind `unsafe impl Sync`). `BUG-22`'s NaN half is refuted
(`repair.rs` uses `unwrap_or(Equal)`). `BUG-17` is unreachable in production.
`DUP-04` has 3 production copies, not 5. `X-BUG-04`'s deadlock is refuted. The
tolerance half of `X-BUG-05` is refuted. `X-DUP-01`'s early-narrowing premise is
refuted. `X-DUP-02` counts were undercounts. `INC-04`/`M-01`'s `tree-support-planner`
consumers sit inside `!has_analysis_contacts` (legacy mesh fallback, not all painted
supports), and two more `PaintSemantic -> &str` copies exist (`run.rs::paint_semantic_name`
and `host.rs::HostPaintRegionLayerView::get_regions`, which is also `BUG-14`).
`INC-06` also covers `simplify_polygon_batch` on both SDK and host, and
`tree-support-planner::douglas_peucker_open` documents why it worked around it.
`MR-018` (`wit_verify::compare_worlds` shared-interface subset check) is intentional
by design because compiled components only embed referenced shared declarations.

**Parity triage** (canonical source checked) reclassified four "parity" findings:

| ID | Verdict | Basis |
|---|---|---|
| `MX-021` wave-overhangs width | INTENTIONAL | PnP-invented flow key, formula in `docs/15` |
| `MX-007` fuzzy-skin tool/order drop | NOT-A-DEVIATION | both fields are always `None` at that stage (ADR-0062) |
| `X-INC-01` lightning truncation | NOT-A-DEVIATION | canonical `Point.hpp::scaled()` truncates |
| `INC-06` simplify tolerance | LATENT API | `slicer-core::polygon_ops::expolygons_simplify` already implements RDP; FIX without DEV row (§4) |

The rest were confirmed as BUG: `MX-003`, `MX-006`, `MX-008`, `MX-011`, and `MR-001`.
`INC-05` is an UNDOCUMENTED-DEVIATION.

**Coverage residue:** the `tree-support-planner` `lib.rs` test module and the
`xtask` test modules were not read (test code is out of scope for this program).

## 3. Highest-impact findings

These findings affect live output, Rust soundness, or commit-gate reliability today:

- **Gate holes `MR-002`, `MR-003`, `MR-005`, `MR-006`, `MR-013`, `MR-015`, `MR-017`:**
  required `xtask` gates can report green on zero guests, dropped/unparseable
  manifests, unparseable Rust files, or missing Orca reference docs (and
  `--summary-from` marks green logs FAIL). Fixed **first** in Packet 01 so every
  remediation packet runs under trustworthy gates.
- **`BUG-01` (soundness):** `crates/slicer-wasm-host/src/dispatch.rs::WasmRuntimeDispatcher`
  has `unsafe impl Sync` over four `RefCell` fields while `pub` `&self` methods on
  `PostpassStageRunner` call `.borrow_mut()` on them — safe Rust callers can cause UB.
- **`MR-001`:** `modules/core-modules/wipe-tower/src/lib.rs::WipeTower::generate_purge_paths`
  computes `cross_section = line_width * layer_height * tower_width` (units `mm³`),
  making `purge_depth = purge_volume / cross_section` a dimensionless row count that
  is then treated as millimetres and divided by `line_width` a second time, plus a
  full-volume prime entity (~2.6× purge at defaults vs canonical
  `WipeTower2::toolchange_Wipe`).
- **`BUG-02`:** `ResolvedConfig`'s hand-written `PartialEq`/`Hash` omit three fields,
  so `RegionMapIR::intern_config` can merge configs that differ in
  `minimum_sparse_infill_area` (sequenced in Packet 18 once parallel orca-gap 54 lands).
- **`BUG-09`:** `dominant_tool_index` tie-breaks via `HashMap` order, so the chosen
  tool can change between identical runs.
- **`MX-002`:** `traditional-support` proposes its anchored collection inside the
  per-entry loop, so a second off-grid entry aborts dispatch.
- **`INC-04` / `M-01`:** `crates/slicer-wasm-host/src/marshal/leaf.rs::paint_semantic_to_string`
  emits `"support-enforcer"` / `"support-blocker"`, while
  `modules/core-modules/tree-support-planner/src/lib.rs::{collect_paint_enforcer_contacts, collect_paint_blocker_polygons}`
  match only `"support_enforcer"` / `"SupportEnforcer"` (and blocker equivalents).
  This silently drops painted enforcers/blockers on the `!has_analysis_contacts`
  legacy mesh fallback (e.g. non-overhanging painted faces) and for any external
  module consuming `PaintLayerView.semantic`.

## 4. Settled design decisions

Each packet inherits these decisions and must not re-open them without the user.

| Topic | Decision |
|---|---|
| `BUG-01` `WasmRuntimeDispatcher` | Fix early in Packet 02: replace the four `postpass_*` `RefCell` fields with `Mutex` (or change `PostpassStageRunner::run_*` to `&mut self` with plain `Vec` fields, matching sibling `take_*`) and delete `unsafe impl Sync`. |
| `BUG-03` `Transform3d` | Make `Transform3d::default()` return `Transform3d::IDENTITY` and give zero-as-identity one shared reader (`effective_matrix` / `is_identity`) that **keeps** treating `[0.0; 16]` as identity for legacy serialized fixtures. Update zero-arm tests (e.g. `sequential_print_clearance_tdd`) to pass an explicit `Transform3d { matrix: [0.0; 16] }`. Route all consumer sites through the shared helper and add a roster test. |
| `BUG-06` scope cross-product | Lazy resolution of combinations actually present, with `resolve_scope_stack` memoized. No user-facing cap. Sequenced in Packet 18 after parallel orca-gap 54. |
| `BUG-08` synthetic layer insert | Renumber all subsequent `global_layer_index` values. Rewrite `finalization_builder_tdd`'s duplicate-pinning test to assert uniqueness and monotonicity, and amend ADR-0052. |
| `BUG-11` bad manifest | Diagnose and skip; fail only if a skipped module is required by the pipeline. |
| Paint semantics (Packet 14) | One canonical snake_case `PaintSemantic` ↔ key mapping owned by `slicer-ir`. Every mapping (all six A1 sites, `crates/slicer-runtime/src/prepass.rs`, `crates/slicer-runtime/src/run.rs::paint_semantic_name`, `crates/slicer-wasm-host/src/host.rs::HostPaintRegionLayerView::get_regions` fixing `BUG-14`, and `tree-support-planner`) routes through it. A `Custom` name equal to a built-in key is rejected at construction. Add a cross-mapping test. Sequenced after parallel orca-gap 54. |
| `INV-03` Custom paint value | `TEST_OR_DOC` (intentional). Host→guest degradation to `ToolIndex(0)` stays (the WIT view has no `Custom`, and `native_host_view_custom_paint_tdd` pins it). Document the contract in `docs/02_ir_schemas.md` and centralize the single normalizer in Packet 14. |
| `INC-06` simplify tolerance | Implement RDP (`slicer_core::polygon_ops::expolygons_simplify` / equivalent ring RDP) when `tolerance_mm > 0.0` while preserving collinear-drop when `tolerance_mm <= 0.0`, on **both** `simplify_polygon` and `simplify_polygon_batch` across native SDK, WASM SDK, and host. **No `DEV` row** (not an OrcaSlicer deviation). Optionally wire `tree-support-planner::douglas_peucker_open` to the host service if host-call overhead is acceptable. Existing `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` stays pinned at `<= 0.0` alongside new positive-tolerance tests. |
| `LLM-02` `AabbTree` | Dedicated Packet 13: replace the brute-force linear scan and unused `mesh` field with a real BVH while keeping `H-MESH` property charters green and orca-gap packet 49 call sites compiling. |
| Legacy `process()` (`MX-019`, `MR-011`) | Retire/delete both deprecated test-only `process()` methods (`// TODO(packet-41): retire`) in Packet 19 (migrating any remaining test assertions to `run_finalization`) rather than patching dead code to allocate entity IDs. |
| Refactor depth | All `SM-*` clusters become typed enums or typestate (split between host/SDK in Packet 15 and core modules in Packet 16). `INV-04` gets one owner module for region-id encode/decode plus range validation of guest ids (no newtype). `INC-08` is narrowed to `SliceRunError` and `FinalizationOutputBuilder::apply_to`'s `Result<_, String>`. |
| `X-INC-01` mm↔units | `slicer-ir` owns `mm_to_units` (round) plus a named truncating variant used only where canonical truncates. Hardcoded `10_000.0` becomes `UNITS_PER_MM`. |
| `BUG-15` shell exec | `TEST_OR_DOC` (canonical code unchanged). Trust-boundary docs note in Packet 19. |
| `BUG-23` overlap certificate | `TEST_OR_DOC` (fast path unchanged). Adversarial differential property test against Clipper2 registered in `test-properties.toml` in Packet 19. |
| `INC-02` read granularity | `TEST_OR_DOC` (documented rationale unchanged). Pinning test in Packet 19. |
| `KEEP` (no packet) | `LLM-09` (`check-literals` requires waivers), `MX-007` (always `None` at wall-postprocess per ADR-0062), `MX-021` (PnP flow formula in `docs/15`), `MR-018` (shared-interface subset check in `wit_verify` is by design), `X-INV-03` (128-bit OS entropy + cardinality check; no defect). |
| `DEFER` (no packet) | `MX-001` → open orca-gap issue 240; `INC-03` → orca-gap packet 60 (owns topological-sort merge and tie-break). |

### 4.1 Property test (`test-properties.toml`) map

Not every packet needs a Proptest record. The table below maps the findings whose
defect class warrants a registered property (new record or widened existing charter,
following `docs/testing/properties.md` and `docs/22_test_quality.md`):

| Packet | Findings | Property target / charter action |
|---|---|---|
| #2 | `BUG-09` | Property: `dominant_tool_index` returns identical tool across random permutations/ties of `WallFeatureFlags` (deterministic tie-break). |
| #4 | `MR-001` | Property: emitted wipe-tower extrusion volume matches `effective_purge_volume` within tolerance across positive `(purge_volume, line_width, layer_height, tower_width)`. |
| #7 | `BUG-05`, `BUG-22`, `X-BUG-01`, `X-BUG-06`, `X-INV-01`, `X-INV-02` | Extend `H-MESH` (or add mesh-boundary property): arbitrary index tables and unsorted/NaN `zs` never panic and always obey `IndexedTriangleSet::try_new` / `ModelLoadOptions::limits`. |
| #10 | `BUG-03`, `INV-04` | Property: `Transform3d` zero-matrix and `IDENTITY` agree across `effective_matrix`; region-id encode/decode round-trips across valid namespaces. |
| #12 | `INC-06` | Property: `simplify_polygon` and `simplify_polygon_batch` agree between native SDK and WASM host for both `tolerance_mm <= 0.0` (collinear) and `tolerance_mm > 0.0` (RDP Hausdorff error bound). |
| #13 | `LLM-02` | Verify existing `H-MESH` charter + differential property: BVH `raycast_all_hits` / `closest_point` match brute-force oracle on random triangle meshes. |
| #18 | `BUG-02` | Widen existing `H-CONFIG-INTERN` generators to mutate `minimum_sparse_infill_area`, `disable_m73`, `printable_height`, and every declared `ResolvedConfig` field. |
| #19 | `BUG-23` | New registered differential property: `certify_disjoint` never returns `true` when exact Clipper2 reports positive overlap on near-touching / adversarial polygons. |

All other packets use standard failing-first unit/integration tests (no synthetic
`test-properties.toml` overhead).

## 5. Coordination with parallel programs

Orca-gap packets **54** and **60** are high-priority parallel workstreams being
developed in another worktree; waiting for them on shared hotspots is intentional.
Re-derive branch/merge status before generating Packets 14 and 18.

| Dependency | Rule |
|---|---|
| Orca-gap packet 54 (two-tier extruder/tool config) | Packet 18 (`BUG-02`, `BUG-06`, `INV-08`) waits for 54 to close and rebases on its `resolve_runtime_scopes` / `resolved_config.rs` rewrite. Packet 14 (`paint-semantic-ssot`, incl. `BUG-14`) waits for 54 as a whole (its `tree-support-planner.toml` and `host.rs` / `marshal/leaf.rs` changes plus guest rebuild). |
| Orca-gap packet 60 (slice-mutating PrePass stages) | Packet 18 (`BUG-13`, `SM-08`) waits for 60. `INC-03` is owned by 60. |
| Orca-gap issue 238 (percent ingestion) | `BUG-20` (Packet 08) edits a different arm of `coerce_value`; land after 238 or rebase cleanly. |
| Orca-gap packets 49, 51, 53, 14, 64 | Each names a symbol this program touches (`AabbTree`, `expolygon_area`, `LayerCollectionBuilder`, `ArachneParams`). Keep the symbols they call compiling. |
| Property charters `H-BOOL`, `H-MESH`, `H-ARACHNE`, `H-DAG`, `H-CONFIG-INTERN` | Dedup (Packet 17) and `AabbTree` BVH (Packet 13) keep the public functions these charters call green. `H-CONFIG-INTERN` widens in Packet 18. |
| Test-quality pins | `native_host_view_custom_paint_tdd` (`INV-03`, kept) and `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop` (`INC-06`, kept for `tolerance_mm <= 0.0` in Packet 12). |

Merge-collision hotspots shared with orca-gap work:
- `crates/slicer-ir/src/resolved_config.rs`
- `crates/slicer-ir/src/slice_ir.rs`
- `crates/slicer-runtime/src/run.rs`
- `crates/slicer-runtime/src/layer_executor.rs`
- `crates/slicer-core/src/algos/paint_segmentation/mod.rs`
- `crates/slicer-wasm-host/src/{host.rs,dispatch.rs,traits.rs,marshal/leaf.rs,marshal/native.rs}`
- `crates/slicer-macros/src/lib.rs`
- `crates/slicer-scheduler/src/manifest.rs`
- `crates/slicer-sdk/src/{traits.rs,host.rs}`
- `modules/core-modules/tree-support-planner/**`

## Packet Queue

The revised 19-packet queue was approved by the user on 2026-12-11. Packet
directories follow `docs/spec_packets/rust-audit-remediation_<NN>_<slug>/` and are
authored with `/spec-packet-generator` from this plan (this plan is each packet's
`backlog_source`). The findings for each packet are the census rows whose `packet`
equals the row number. Packets are `draft` until separately approved. Dependencies
serialize generation and implementation as stated, and `—` means none.

| # | packet slug | goal (one sentence) | findings | depends on | status | packet dir |
|---|---|---|---|---|---|---|
| 1 | ci-gate-fail-closed | Make every required `xtask` CI, commit, and packaging gate fail closed instead of silently passing. | MR-002, MR-003, MR-005, MR-006, MR-013, MR-015, MR-017 | — | generated | `docs/spec_packets/rust-audit-remediation_01_ci-gate-fail-closed` |
| 2 | live-bugs-and-soundness | Fix output-affecting live bugs with no parallel owner and remove the unsound `unsafe impl Sync` over `RefCell`. | BUG-01, BUG-09, MX-002, BUG-12/DUP-02, BUG-16 | #1 | generated | `docs/spec_packets/rust-audit-remediation_02_live-bugs-and-soundness` |
| 3 | ast-gate-tightening-and-xtask | Close AST blind spots in `check-literals` and `check-test-quality` and harden `compact-specs` and `rustc_driver`. | MR-004, MR-007, MR-008, MR-009, MR-014, MR-016 | #1 | generated | `docs/spec_packets/rust-audit-remediation_03_ast-gate-tightening-and-xtask` |
| 4 | wipe-tower-purge-parity | Fix the dimensional-analysis over-purge bug to purge canonical volume once per tool change and unify `printable_area` fallback. | MR-001, MR-010 | #1 | generated | `docs/spec_packets/rust-audit-remediation_04_wipe-tower-purge-parity` |
| 5 | module-canonical-parity | Fix eight confirmed canonical-parity findings across support, fuzzy-skin, infill, overhang classification, and the lightning host boundary. | MX-003, MX-006, MX-008, MX-011, MX-022, MX-023, MX-024, MX-025 | #1 | generated | `docs/spec_packets/rust-audit-remediation_05_module-canonical-parity` |
| 6 | skeletal-sentinel-and-layer-precision | Resolve `slicer-core` skeletal `edge_length` sentinel drift and `layer-planner-default` `f32` `Z_EPS` precision above ~8.4 mm. | INC-05, MX-015, X-BUG-05, X-DUP-01 | #1 | generated | `docs/spec_packets/rust-audit-remediation_06_skeletal-sentinel-and-layer-precision` |
| 7 | mesh-input-hardening | Validate untrusted mesh, 3MF ZIP archive, and Z-plane inputs at the boundary. | BUG-05, BUG-22, X-BUG-01, X-BUG-06, X-INV-01, X-INV-02 | #1 | generated | `docs/spec_packets/rust-audit-remediation_07_mesh-input-hardening` |
| 8 | numeric-and-allocator-hardening | Remove panics, underflow, overflow, NaN hazards, and global-allocator TLS drop fragility on SDK- and host-reachable paths. | BUG-17..21, X-BUG-02..04, MX-010, MX-016, MX-020, M-02, MR-012 | #1 | generated | `docs/spec_packets/rust-audit-remediation_08_numeric-and-allocator-hardening` |
| 9 | module-loading-and-error-boundaries | Turn panics, debug-only boundary checks, and discarded module push errors into typed errors or load diagnostics. | BUG-10, BUG-11, INV-05, INV-06, INV-07, INC-01, INC-07, INC-08, LLM-06, MX-012 | #1 | generated | `docs/spec_packets/rust-audit-remediation_09_module-loading-and-error-boundaries` |
| 10 | transform-and-coord-ssot | Make `Transform3d::default()` return `IDENTITY` with shared zero-as-identity decoding, unify `mm_to_units`, and centralize region-id namespaces. | BUG-03, X-INC-01, INV-04 | #1 | generated | `docs/spec_packets/rust-audit-remediation_10_transform-and-coord-ssot` |
| 11 | layer-and-parallel-vec-invariants | Enforce synthetic-layer renumbering (ADR-0052), `variant_chain`-aware lookup, and parallel-vector/finiteness invariants. | BUG-07, BUG-08, INV-01, INV-02, M-03/MX-004, M-04, M-05, MX-017 | #10 | generated | `docs/spec_packets/rust-audit-remediation_11_layer-and-parallel-vec-invariants` |
| 12 | simplify-tolerance | Honour `tolerance_mm > 0.0` via RDP (collinear-drop at `<= 0.0`) on `simplify_polygon` and `simplify_polygon_batch`, with no `DEV` row. | INC-06 | #1 | generated | `docs/spec_packets/rust-audit-remediation_12_simplify-tolerance` |
| 13 | aabb-tree-bvh | Replace `slicer-core::aabb_tree::AabbTree`'s brute-force linear scan and unused `mesh` field with a real BVH. | LLM-02 | #7 | generated | `docs/spec_packets/rust-audit-remediation_13_aabb-tree-bvh` |
| 14 | paint-semantic-ssot | Establish one canonical snake_case `PaintSemantic` key mapping across host, runtime, scheduler, CLI, and modules, fixing `BUG-14` and documenting `INV-03`. | INC-04/DUP-01, M-01, BUG-04, BUG-14, MX-005, INV-03 (doc) | #1, orca-gap 54 closed | generated | `docs/spec_packets/rust-audit-remediation_14_paint-semantic-ssot` |
| 15 | host-and-sdk-state-machines | Replace bool/Option/string state clusters in host, runtime, SDK, and macro crates with typed enums or typestate. | SM-01..07, X-SM-01 | #11 | generated | `docs/spec_packets/rust-audit-remediation_15_host-and-sdk-state-machines` |
| 16 | module-state-machines | Replace bool/Option state clusters in core WASM modules (`tree-support-planner`, `part-cooling`) with typed enums. | X-SM-02/M-07, MX-009 | #15 | generated | `docs/spec_packets/rust-audit-remediation_16_module-state-machines` |
| 17 | helper-dedup | Collapse duplicated geometry, role, parameter, support-pitch, and bridge-flow helpers onto single owners behind unchanged public APIs. | DUP-03..09, X-DUP-02, M-06, MX-014, MX-026 | #16,#5 | generated | `docs/spec_packets/rust-audit-remediation_17_helper-dedup` |
| 18 | orca-gap-gated | Land the findings overlapping orca-gap packets 54 and 60 once both close. | BUG-02, BUG-06, BUG-13/SM-08, INV-08 | #1, orca-gap 54 and 60 closed | generated | `docs/spec_packets/rust-audit-remediation_18_orca-gap-gated` |
| 19 | hygiene-and-pins | Retire dead/deprecated surface (incl. legacy `process()`), stale comments, ceremonial wrappers, and xtask nits; add `BUG-15` doc, `BUG-23` PBT, and `INC-02` pin. | LLM-01, LLM-03..05, LLM-07, LLM-08, LLM-10, MX-013, MX-018, MX-019, MR-011, X-INC-02, X-LLM-01, BUG-15 (doc), BUG-23 (pbt), INC-02 (pin) | #17 | generated | `docs/spec_packets/rust-audit-remediation_19_hygiene-and-pins` |

### Per-packet notes

- **#1:** Runs **before** all code packets so `build-guests --check`, `check-literals`,
  `check-test-quality`, `gen-config-docs --check`, `dist`, `sync-agents`, and
  `test --summary-from` fail closed. Gate changes must not weaken any existing check.
- **#2:** For `BUG-01`, remove `unsafe impl Sync` by swapping `postpass_*` `RefCell`s
  to `Mutex` or switching `PostpassStageRunner::run_*` to `&mut self` + plain `Vec`.
  For `BUG-16`, use `ir.metadata.layer_count` (matching `slice_stats`) and coordinate
  marker semantics with orca-gap issue 207. `MX-002` touches `traditional-support`
  (requires guest rebuild + `build-guests --check`).
- **#3:** `MR-004` (`#[cfg(test)]` fns/impls and `cfg(all(test, ...))`) may surface
  new `check-literals` violations across the workspace; fix them in the same packet.
- **#4:** Largest G-code delta in the program. Measure purge volume against canonical
  `WipeTower2::toolchange_Wipe` on the default multi-tool fixture before and after
  the fix, rebuild `wipe-tower` guest, and update `DEV-169`.
- **#5:** Canonical check first for each of the eight findings; rebuild affected guests
  and verify `build-guests --check`. Keep grid, gyroid-nozzle, rectilinear-nozzle,
  canonical-host-service, and lightning changes in their approved isolated commits.
  The lightning WIT bump and full guest rebuild share one commit. The bridging FWD
  remains ASSIGNED to packet 17, not CLOSED; the parent pins the final ledger only
  after independent review.
- **#6:** For `INC-05`, unify on `Option<f64>` or canonical sentinel with a DEV row;
  run `slicer-core` tests with `--features host-algos`. For `MX-015`/`X-BUG-05`/`X-DUP-01`,
  keep dedup/comparison precision in `f64` before narrowing to `f32`, and rebuild
  `layer-planner-default` guest.
- **#7:** Apply `ModelLoadOptions::limits` to every ZIP member read. Keep plain
  `IndexedTriangleSet` serde compatibility alongside `try_new`.
- **#8:** `X-BUG-03`/`X-BUG-04` add a small RAII drop guard around `IN_ACCOUNTING`
  and `CTX_STACK` in `crates/slicer-runtime/src/report/allocator.rs`. Coordinate
  `BUG-20` with orca-gap issue 238 (`coerce_value`; 238 edits the
  `float`/`float_or_percent` arms and their registration, this packet the `int`
  arm — no shared symbols, merge-order only). The sort-comparator half of
  `X-BUG-02`/`MX-016` was closed by packet 06 `c43e8809` (`f64::total_cmp` at both
  Z-plane sorts); this packet adds the remaining scalar non-finite boundary
  validation and keeps AC-7 as a regression pin. Rebuild the affected guests —
  `layer-planner-default`, `traditional-support-planner`, `tree-support-planner`,
  and `seam-planner-default` (`MX-010`) — plus every guest whose fingerprint
  closure contains the edited `slicer-core` sources (the affected closure,
  previously measured at 58 of about 69 guests, not every guest); run the full
  `cargo xtask build-guests` followed by `--check` regardless.
- **#9:** `MX-012` touches `support-surface-ironing` (rebuild guest; do **not** touch
  `BASE_SPEED`, which is deferred to issue 240).
- **#10:** Verify every `Transform3d::default()` test site; update intentional
  zero-matrix tests (`sequential_print_clearance_tdd`, etc.) to `Transform3d { matrix: [0.0; 16] }`
  so `effective_matrix`'s legacy zero-as-identity arm stays exercised.
- **#11:** Amend `ADR-0052` alongside `BUG-08`. Rebuild affected guests
  (`seam-placer`, `seam-planner-default`, `infill-linker`).
- **#12:** Update both `simplify_polygon` and `simplify_polygon_batch` across native
  SDK, WASM SDK, and host. Preserve `sdk_native_simplify_polygon_matches_wasm_host_collinear_drop`
  at `tolerance_mm <= 0.0`, add positive-tolerance RDP parity tests, and evaluate
  retiring `tree-support-planner::douglas_peucker_open`.
- **#13:** Keep `AabbTree` public API identical for orca-gap packet 49 and verify
  `H-MESH` plus a brute-force differential property test.
- **#14:** Touches `tree-support-planner` (rebuild guest + `build-guests --check`).
  Consolidate all `PaintSemantic -> &str` sites including `run.rs::paint_semantic_name`
  and `host.rs::HostPaintRegionLayerView::get_regions` (`BUG-14`). Expect support
  fixture updates wherever `!has_analysis_contacts` painted enforcers/blockers apply.
- **#16:** Rebuild `tree-support-planner` and `part-cooling` guests and run
  `build-guests --check`.
- **#17:** The approved Shape B amendment adds `MX-026` for the triplicated
  bridge thread-base/emitted-bead derivation in gyroid-infill,
  rectilinear-infill, and wave-overhangs. Packet 05's bridging FWD-05 remains
  **ASSIGNED, NOT CLOSED** until packet 17 lands green; packet 05 is a
  prerequisite alongside packet 16. The implementation lane does not add the
  section-6 ledger row or close that FWD.
- **#18:** Re-derive orca-gap 54/60 status at start. Prefer macro-generating
  `PartialEq`/`Hash` in `declare_resolved_config!` for `BUG-02`, and widen
  `H-CONFIG-INTERN` generators to mutate every declared field.
- **#19:** Delete deprecated `SkirtBrim::process` (`MX-019`) and `WipeTower::process`
  (`MR-011`) after migrating any remaining test coverage to `run_finalization`.
  Register the `BUG-23` Clipper2 differential property in `test-properties.toml`
  with measured Windows profiles.

## 6. Ledger

Each implemented packet adds one row: packet #, closing commit (re-derive, never
amend after recording), census ids closed, and verification commands run. Do not
record frozen counts.

| # | closed ids | commit | verification |
|---|---|---|---|
| 1 | MR-002, MR-003, MR-005, MR-006, MR-013, MR-015, MR-017 | a55a98138b21681c35441ae7726d8201e6b84e7a | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p xtask --bin xtask`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask build-guests --check`; `cargo xtask gen-config-docs --check`; `cargo xtask sync-agents --check`; `cargo xtask dist --edition developer --plan`; `cargo xtask sync-agents` |
| 2 | BUG-01, BUG-09, BUG-12, BUG-16, DUP-02, MX-002 | fbdb762fd98fe5a5468dc963fad33658771f1f08 | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p slicer-wasm-host --test contract -- runtime_dispatcher_is_send_and_sync_without_an_unsafe_impl`; `cargo test -p slicer-wasm-host --test contract -- concurrent_postpass_dispatch_records_every_call`; `cargo test -p slicer-wasm-host --test contract -- capture_drains_empty_and_skip_unbatched_calls`; `cargo test -p slicer-runtime --lib -- dominant_tool_index`; `cargo xtask test --summary --properties --property H-RUNTIME-TOOL-DOMINANCE --tier routine`; `cargo xtask test --summary --properties --property H-RUNTIME-TOOL-DOMINANCE --tier extended`; `cargo test -p slicer-model-io --test model_loader_tdd`; `cargo test -p slicer-runtime --lib -- subdivided_only_paint_tools_are_discovered_by_host_readers`; `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd -- region_mapping_`; `cargo test -p slicer-runtime --test executor -- cube_4color`; `cargo test -p slicer-runtime --test executor -- paint_channel_consumer_paths`; `cargo test -p slicer-runtime --test integration -- two_tier_tool_identity_run_path`; `cargo test -p slicer-runtime --test e2e -- cube_painted`; `cargo test -p traditional-support --test traditional_support_tdd`; `cargo test -p slicer-runtime --test e2e -- acceptance_gate_gaps`; `cargo test -p slicer-runtime --test e2e -- layer_count_ignores_config_block_comment_text`; `cargo xtask build-guests --check`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-fmt`; `rg -q 'no longer derives' docs/adr/0051-gcode-marker-contract-ownership.md`; `rg -q 'SliceOutcome.layer_count' docs/09_progress_events.md`; `rg -q 'run_gcode_postprocess' docs/04_host_scheduler.md`; `rg -q '^## H-RUNTIME-TOOL-DOMINANCE' docs/testing/properties.md`; `rg -q 'H-RUNTIME-TOOL-DOMINANCE' docs/testing/proptest-runtime-evidence.md`; `rg -q 'H-RUNTIME-TOOL-DOMINANCE' docs/testing/proptest-rollout-evidence.md` |
| 3 | MR-004, MR-007, MR-008, MR-009, MR-014, MR-016 | b9452ef64808b9251681182ce09b053b39e01ee1 | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p xtask --bin xtask`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-literals crates/slicer-ir/src/belt.rs crates/slicer-scheduler/src/execution_plan.rs`; `cargo xtask check-literals crates/slicer-wasm-host crates/slicer-sdk`; `cargo xtask check-test-quality`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo xtask gen-config-docs --check`; `cargo xtask sync-agents --check` |
| 4 | MR-001, MR-010 | 60ad5c407c1fc694d2218c88c632922bc18f49c5 | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p wipe-tower`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-runtime --test executor -- finalization_live_tdd::live_finalization_dispatch_merges_wipe_tower_entity_pushes`; `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower`; `cargo xtask test --summary --properties --property H-WIPE-TOWER --tier routine`; `cargo xtask test --summary --properties --property H-WIPE-TOWER --tier extended`; `cargo xtask check-deviations`; `cargo xtask check-deviations --check`; `cargo xtask gen-config-docs --check`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-fmt`; `rg -n 'parse_printable_area' modules/core-modules/wipe-tower/src/lib.rs`; `! rg -U 'prime\s+entity' modules/core-modules/wipe-tower/src/lib.rs`; `! rg -n 'observed_rows, 0|rows_zero' modules/core-modules/wipe-tower/src/property_tests.rs`; `rg -q 'sets the scan-line row count' docs/DEVIATION_LOG.md && ! rg -q "prime entity's extruded length" docs/DEVIATION_LOG.md`; `rg -A 90 '^## H-WIPE-TOWER' docs/testing/properties.md | rg -q 'row pitch'`; `rg -A 8 '^## H-WIPE-TOWER' docs/testing/properties.md | rg -q 'generator_version = 2'`; `rg -A 12 'id = "H-WIPE-TOWER"' test-properties.toml | rg -q 'generator_version = 2'`; `rg -q 'rust-audit-remediation_04' docs/testing/proptest-rollout-evidence.md`; `git diff --check` |
| 6 | INC-05, MX-015, X-BUG-05, X-DUP-01 | c43e88092f74047d1e00d0162a1f6536849784cf | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-literals`; `cargo check -p slicer-core --features host-algos --all-targets`; `rg -n 'fn (edge_length|nearest_edge_length)\b' crates/slicer-core/src/skeletal_trapezoidation/`; `cargo test -p slicer-core --features host-algos --lib -- skeletal_trapezoidation::graph::tests::edge_length`; `cargo test -p slicer-core --features host-algos --test centrality -- twin_less_edge_is_not_central`; `cargo test -p slicer-core --features host-algos --test propagation -- twin_less_edge_gets_no_transition`; `cargo test -p slicer-core --features host-algos --test propagation -- twin_less_edges_never_carry_transitions`; `cargo test -p slicer-core --features host-algos --test skeletal_trapezoidation -- nearest_beding_skips_unresolvable_length`; `cargo test -p slicer-core --features host-algos --no-fail-fast`; `cargo test -p layer-planner-default --test layer_planning_tdd -- plane_dedup_holds_across_f32_rounding_boundary`; `cargo test -p layer-planner-default --test layer_planning_tdd -- emitted_plane_zs_stay_strictly_ascending`; `cargo test -p layer-planner-default --test layer_planning_tdd -- distinct_planes_beyond_z_eps_stay_separate`; `cargo test -p layer-planner-default --test layer_planning_tdd -- raft_plane_dedup_matches_model_layer_precision`; `cargo test -p layer-planner-default`; `cargo xtask test --summary --properties --property M-LAYERS-SEQ --property M-LAYERS-MERGE --tier routine`; `cargo xtask build-guests --force`; `cargo xtask build-guests --check`; `rg -q "narrowed from the planner's \`f64\`" docs/02_ir_schemas.md`; `cargo xtask test --summary --workspace`; `cargo xtask sync-agents --check` |
| 10 | BUG-03, X-INC-01, INV-04 | f56dde5092fdedb00101127b9f42ee536ebae442 | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo xtask sync-agents`; `cargo xtask sync-agents --check`; `cargo xtask test --summary --workspace`; `cargo xtask test --summary --properties --tier routine --property H-IR-ANCHORS --property H-COORD --property H-IDS --property H-IR-SERDE --property H-CONFIG-INTERN --property H-CHAINS --property H-TRANSFORM --property H-REGION-IDS`; `cargo test -p slicer-ir --test ir_tests -- transform3d_default_is_the_identity`; `cargo test -p slicer-ir --test ir_tests -- identity_readers_distinguish_zero_identity_and_translation`; `cargo test -p slicer-ir --lib -- belt::tests`; `cargo test -p slicer-core --features host-algos --lib -- transform_point3_tests`; `cargo test -p slicer-core --features host-algos --lib -- zero_matrix_contours_equal_identity_contours`; `rg 'test result: ok\. [1-9]' target/test-output.log`; `cargo test -p slicer-model-io --test world_z_canonical_surface_tdd -- zero_transform_extent_equals_identity_transform_extent`; `cargo test -p slicer-model-io --lib -- world_aabb_and_union_treat_a_zero_transform_as_identity`; `cargo test -p slicer-model-io --test bed_placement_tdd -- place_bare_mesh_zero_transform_shifts_vertices_like_identity`; `cargo test -p slicer-model-io --test world_z_canonical_surface_tdd -- legacy_zero_matrix_object_mesh_reads_as_identity`; `cargo test -p slicer-wasm-host --test unit -- object_bounds_zero_transform_equals_identity_across_all_worlds`; `cargo test -p slicer-gcode --test by_object_emission_tdd -- object_world_xy_centre_zero_transform_equals_identity`; `cargo test -p slicer-core --test polygon_tree_tdd`; `cargo test -p slicer-ir --lib -- polygon_predicate`; `cargo test -p slicer-sdk --features test --lib -- host_batch`; `rg -n '10_000\.0' crates/slicer-ir/src/polygon_predicate.rs crates/slicer-core/src/polygon_tree.rs`; `cargo test -p slicer-ir --lib -- mm_to_units_truncating_matches_canonical_truncation_at_a_tie`; `cargo test --manifest-path modules/core-modules/lightning-infill/feasibility-kernel/Cargo.toml --lib`; `cargo test -p slicer-ir --lib -- region_id`; `cargo test -p slicer-sdk --features test --test smoke -- coords`; `cargo test -p slicer-wasm-host --lib -- region_origin_tests`; `cargo test -p slicer-ir --lib -- validate_guest_region_id_rejects_the_host_staging_marker`; `cargo test -p slicer-ir --test ir_tests -- modifier_region_namespace_is_disjoint_from_regular_ids`; `git status --porcelain crates/slicer-runtime/tests/fixtures/lightning_baseline/`; `rg -q 'Transform3d::IDENTITY' docs/08_coordinate_system.md`; `rg -q 'mm_to_units_truncating' docs/08_coordinate_system.md`; `rg -q 'one-expression delegates' docs/08_coordinate_system.md`; `rg -q 'slicer-ir/src/region_id.rs' docs/02_ir_schemas.md`; `rg -q 'validate_guest_region_id' docs/02_ir_schemas.md`; `rg -q 'region_id::modifier_sub_region_id' docs/02_ir_schemas.md`; `rg -q '^## H-TRANSFORM' docs/testing/properties.md && rg -q '^## H-REGION-IDS' docs/testing/properties.md`; `rg -q 'rust-audit-remediation_10_transform-and-coord-ssot' docs/adr/0073-*.md`; `rg -q 'mm_to_units_truncating' AGENTS.md` |
| 12 | INC-06 | 64e15119c0b45fc47853d3862fa0042f2847c16a | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p slicer-core --features host-algos --lib`; `cargo test -p slicer-sdk --features test --test host_wrappers_tdd`; `cargo test -p slicer-wasm-host --test contract -- host_simplify`; `cargo test -p slicer-wasm-host --lib -- sdk_native_simplify_polygon`; `cargo test -p tree-support-planner --lib -- simplify_ring`; `cargo test -p slicer-runtime --test integration -- host_bridge_roundtrip`; `cargo test -p slicer-wasm-host --features property_testing --test property_host_services -- simplify_polygon_parity_controls`; `cargo xtask test --properties --property H-SIMPLIFY-PARITY --tier routine --seed 37`; `cargo xtask test --properties --property H-SIMPLIFY-PARITY --tier extended --seed 37`; `cargo xtask build-guests --check`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask test --summary --workspace`; `rg -q 'Douglas-Peucker' docs/05_module_sdk.md && rg -q 'simplify_polygon_batch' docs/05_module_sdk.md`; `rg -q 'simplify-polygon' docs/03_wit_and_manifest.md && rg -q 'simplify_polygon_mm' docs/03_wit_and_manifest.md`; `rg -q '^## H-SIMPLIFY-PARITY' docs/testing/properties.md`; `rg -q 'H-SIMPLIFY-PARITY' test-properties.toml`; `rg -c 'simplify_polygon' docs/DEVIATION_LOG.md`; `git diff --check` |
| 9 | BUG-10, BUG-11, INV-05, INV-06, INV-07, INC-01, INC-07, INC-08, LLM-06, MX-012 | 99076e19debe697bbc73ba772d9de351f1bea908 | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p slicer-scheduler --test scheduler_integration`; `cargo test -p slicer-scheduler --test scheduler_unit`; `cargo test -p slicer-scheduler --test scheduler_contract`; `cargo xtask test --summary --properties --property H-CONFIG-BOUNDS --tier routine` (registry-backed runner; the packet's Verification section prescribes it because a plain `cargo test` of `property_config.rs` fails by design with `missing_property_context`); `cargo test -p slicer-scheduler --features property_testing --test property_config_contracts`; `cargo test -p slicer-gcode --test gcode_emit_tdd`; `cargo test -p slicer-model-io --test bed_placement_tdd`; `cargo test -p slicer-ir --test ir_tests`; `cargo test -p slicer-macros --test all_worlds_glue_tdd`; `cargo test -p slicer-sdk --test finalization_builder_tdd`; `cargo test -p slicer-wasm-host --test contract`; `cargo test -p slicer-runtime --test integration`; `cargo test -p slicer-runtime --test contract`; `cargo test -p slicer-runtime --test plugin_acceptance_tdd`; `cargo test -p slicer-runtime --test executor`; `cargo test -p slicer-runtime --test e2e`; `cargo test -p pnp-cli --test layer_range_scope_visual_debug_tdd`; `cargo test -p pnp-cli --bin pnp_cli`; `cargo build -p slicer-core --features host-algos --all-targets`; `cargo check -p slicer-core --features host-algos --all-targets`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-deviations --check`; `cargo xtask check-fmt`; `cargo xtask test --summary --workspace` (VERDICT: PASS, exit 0); `rg -q 'SkippedRequiredModule' docs/04_host_scheduler.md`; `rg -q 'Option<SemVer>' docs/04_host_scheduler.md`; `rg -q 'a malformed external manifest' docs/17_agent_debugging.md`; `rg -q 'an integrated tier-5 registration' docs/17_agent_debugging.md`; `rg -q 'and every later declared version' docs/19_visual_debug.md`; `rg -q 'exclusive upper bound' docs/03_wit_and_manifest.md`; `rg -q 'support_paths' docs/05_module_sdk.md`; `rg -q 'FinalizationApplyError' docs/05_module_sdk.md`; `rg -q 'SliceRunError' docs/05_module_sdk.md` |
| 18 | BUG-02, BUG-06, BUG-13, SM-08, INV-08 | 784168b7d74e274a4e38109436d844fe952edb9c | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask build-guests --check`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask gen-config-docs --check`; `cargo xtask sync-agents --check`; `cargo test -p slicer-ir --test resolved_config_eq_hash_cover_tdd`; `cargo test -p slicer-ir --test config_view_encapsulation_tdd`; `cargo test -p slicer-ir --lib -- machine_limit_distinct_variants_emit_pair_in_config_map`; `cargo xtask test --summary --properties --property H-CONFIG-INTERN --tier routine` (step 3 run token `514d6db283e306bcf575b2213c497760`); `cargo xtask test --summary --properties --property H-CONFIG-INTERN --tier extended` (step 3 run token `e65cf1e7e8def7bd442830543fd29bd7`); `cargo test -p slicer-runtime --lib -- resolve_runtime_scopes`; `cargo test -p slicer-runtime --test unit -- blackboard`; `cargo test -p slicer-runtime --test executor -- minimum_sparse_infill_area`; `cargo test -p slicer-wasm-host --test contract`; `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd`; `cargo test -p slicer-runtime --test integration -- per_extruder_nozzle_diameter_drives_distinct_line_widths`; `cargo xtask test --summary --workspace` (VERDICT: PASS, exit 0); `rg -c 'impl PartialEq for ResolvedConfig|impl std::hash::Hash for ResolvedConfig' crates/slicer-ir/src/resolved_config.rs` (exit 1); `rg -c 'impl ::core::cmp::PartialEq for ResolvedConfig' crates/slicer-ir/src/resolved_config.rs`; `rg -c 'debug_assert' crates/slicer-runtime/src/blackboard.rs` (exit 1); `rg -c 'fn envelope' crates/slicer-ir/src/slice_ir.rs` (exit 1); `rg -n 'machine_max_' modules/ --glob '*.toml'` (exit 1); `rg -q 'ConfigFieldCompare' docs/02_ir_schemas.md`; `rg -q 'every declared field' docs/02_ir_schemas.md`; `rg -q 'declared field roster' docs/02_ir_schemas.md`; `rg -q 'ReplaceAfterTier2Write' docs/04_host_scheduler.md`; `rg -q 'type-directed' docs/05_module_sdk.md`; `rg -q 'max_declared_mutations' docs/testing/properties.md`; `rg -q 'H-CONFIG-INTERN' docs/testing/proptest-ir-config-evidence.md`; `rg -q 'max_declared_mutations' docs/testing/proptest-rollout-evidence.md`; `git diff --check` |
| 5 | MX-003, MX-006, MX-008, MX-011, MX-022, MX-023, MX-024, MX-025 | b36cfae88491acd405eebfffa0c78f06ee4352e3 | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p traditional-support-planner -p fuzzy-skin -p gyroid-infill -p rectilinear-infill -p lightning-infill -p overhang-classifier-default`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-runtime --test integration -- support_agg_rasterizer_tdd::`; `cargo xtask test --summary --properties --property M-SUPPORT-GRID --property M-FUZZY-SPAN-PRESERVATION --property M-FUZZY-DISPLACEMENT --property M-GYROID-PHASE --property M-GYROID-CLIP --property M-RECTILINEAR-SCAN --property M-RECTILINEAR-SPACING --property H-LIGHTNING-SEEDS --property H-LIGHTNING-TREES --property H-OVERHANG-SPEED --tier extended`; `cargo test -p slicer-schema --test dragon_curve_wit_snapshot_tdd`; `cargo test -p slicer-wasm-host --test contract source_identity_repair_tdd`; `cargo xtask gen-config-docs`; `cargo xtask gen-config-docs --check`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-deviations --check`; `cargo xtask test --summary --workspace` (VERDICT: PASS, exit 0); `git diff --check` |
| 7 | BUG-05, BUG-22, X-BUG-01, X-BUG-06, X-INV-01, X-INV-02 | c3217b08b6c9d0bbed4db7864980f150b08b580c | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-ir --test mesh_validation_tdd`; `cargo test -p slicer-core --features host-algos --test triangle_mesh_slicer_tdd`; `cargo test -p slicer-core --features host-algos --lib`; `cargo test -p slicer-core --features host-algos --no-fail-fast`; `cargo test -p slicer-model-io --test model_loader_tdd`; `cargo test -p slicer-model-io --lib`; `cargo test -p slicer-helpers --lib`; `cargo test -p slicer-helpers --test repair_tdd`; `cargo test -p slicer-helpers --test decimate_tdd`; `cargo test -p slicer-helpers --test split_tdd`; `cargo test -p slicer-helpers --features property_testing --test property_helper_controls`; `cargo test -p slicer-wasm-host --test contract`; `cargo test -p slicer-gcode --features property_testing --test property_gcode -- gcode_feedrate_controls`; `cargo test -p slicer-gcode --features property_testing --test property_gcode -- gcode_emission_controls`; `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd`; `cargo test -p slicer-gcode --test gcode_emit_format_tdd`; `cargo test -p slicer-gcode --test gcode_emit_tdd`; `cargo xtask test --summary --properties --property H-MESH-BOUNDARY --tier routine`; `cargo xtask test --summary --properties --property H-IO-3MF-LIMITS --tier routine`; `cargo xtask test --summary --properties --property H-IO-ID --property H-IO-EXTENT --property H-IO-PLACEMENT --property H-IO-3MF-LIMITS --tier routine`; `cargo xtask test --summary --properties --property H-HELPERS-SPLIT --tier routine`; `cargo xtask test --summary --properties --property H-GCODE-FEEDRATE --tier routine`; `cargo xtask test --summary --properties --property H-GCODE-FEEDRATE --tier extended`; `cargo xtask test --summary --properties --property H-GCODE-EMIT --tier routine`; `cargo xtask test --summary --properties --property H-GCODE-EMIT --tier extended`; `cargo xtask test --summary --properties --property H-GCODE-SERIALIZE --tier routine`; `cargo xtask test --summary --properties --property H-GCODE-TEMPLATE --tier routine`; `cargo xtask test --summary --properties --tier routine`; `cargo xtask test --summary --properties --property H-CONFIG-INTERN --tier routine`; `cargo xtask gen-config-docs --check`; `cargo xtask check-deviations --check`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-fmt`; `cargo xtask test --summary --workspace` (VERDICT: PASS, exit 0); `git diff --check` |
| 8 | BUG-17, BUG-18, BUG-19, BUG-20, BUG-21, X-BUG-02, X-BUG-03, X-BUG-04, M-02, MX-010, MX-016, MX-020, MR-012 | c38cdca85ee7f57fb1a09933082d78abf3c2dcac | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-deviations --check`; `cargo xtask gen-config-docs --check`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-core --features host-algos --lib`; `cargo test -p slicer-core --features host-algos --test beading_limited`; `cargo test -p slicer-config --test typed_scope_ingestion_tdd`; `cargo test -p layer-planner-default`; `cargo test -p traditional-support-planner --lib -- plan_candidate_declines_on_empty_layer_plan`; `cargo test -p traditional-support-planner --features property_testing --lib -- traditional_planner_controls`; `cargo test -p traditional-support-planner --test agg_rasterizer_tdd --test traditional_family_tdd`; `cargo test -p traditional-support-planner --lib`; `cargo test -p seam-planner-default`; `cargo test -p tree-support-planner --lib`; `cargo test -p slicer-runtime --lib`; `cargo xtask test --summary --properties --property M-SUPPORT-GRID --property M-SUPPORT-RASTER --property M-SUPPORT-HOLES --property M-SUPPORT-TERRITORY --tier routine`; `cargo xtask test --summary --properties --property M-SUPPORT-GRID --property M-SUPPORT-RASTER --property M-SUPPORT-HOLES --property M-SUPPORT-TERRITORY --tier extended`; `cargo xtask test --summary --properties --property M-LAYERS-SEQ --property M-LAYERS-MERGE --tier routine`; `cargo xtask test --summary --properties --property M-LAYERS-SEQ --property M-LAYERS-MERGE --tier extended`; `cargo xtask test --summary --properties --tier routine`; `rg -q AccountingGuard docs/16_slicer_report.md`; `rg -q InCellOffsetError docs/testing/properties.md`; `cargo test -p xtask --bin xtask -- properties::executor::tests::property_scad_supervision_covers_generation_shrink_and_descendants --exact --nocapture`; `cargo xtask test --summary --workspace` (VERDICT: PASS, exit 0); `git diff --check a4e972a81d5b1a7e5805882622c0a6fb4ca4a95e..c38cdca85ee7f57fb1a09933082d78abf3c2dcac` |
| 11 | BUG-07, BUG-08, INV-01, INV-02, M-03, M-04, M-05, MX-004, MX-017 | 5440afb545208f86a16d67682f8e2f473599b41a | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-deviations --check`; `cargo xtask gen-config-docs --check`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- insert_synthetic_layer_after_inserts_at_position`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- recorded_ops_address_pre_insert_layers_after_a_synthetic_insert`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- recorded_ops_compose_across_two_synthetic_inserts`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- synthetic_insert_preserves_intentional_anchored_index_sharing`; `cargo test -p slicer-runtime --test executor -- slice_resolution_uses_global_layer_index_not_vec_position`; `cargo test -p slicer-runtime --lib -- region_map_keys_use_the_slice_global_layer_index_not_its_position`; `cargo test -p slicer-ir --test ir_invariant_tdd -- find_region_mut_matches_the_full_source_identity`; `cargo test -p slicer-runtime --lib -- chain_differing_regions_take_their_own_resolved_config`; `cargo test -p slicer-runtime --lib -- chain_differing_siblings_take_their_own_bridge_sites`; `cargo test -p slicer-ir --test ir_invariant_tdd -- support_plan_skeleton_rejects_a_wall_count_mismatch`; `cargo test -p slicer-ir --test ir_invariant_tdd -- entity_speed_profile_validates_against_the_target_point_count`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- point_speed_factors_length_mismatch`; `cargo test -p seam-placer --lib -- rotate_wall_loop`; `cargo test -p seam-placer --test seam_placer_dispatch_tdd -- mismatched_parallel_arrays_report_non_fatal_code_8`; `cargo test -p seam-planner-default --lib -- visibility`; `cargo test -p infill-linker --test anchor_length_tdd`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- insert_synthetic_layer_out_of_bounds_errors`; `cargo test -p slicer-ir --test ir_invariant_tdd -- renumber_rows_for_insert_rejects_u32_max`; `cargo test -p slicer-ir --test ir_invariant_tdd -- mismatched_skeleton_round_trips_through_json_and_fails_validate`; `cargo test -p slicer-wasm-host --test contract -- support_plan_query_view_rejects_a_mismatched_skeleton`; `cargo test -p slicer-ir --test ir_invariant_tdd -- find_region_mut_never_decodes_a_namespace_id`; `cargo test -p slicer-runtime --test contract -- wit_drift`; `cargo test -p slicer-wasm-host --lib -- finalization_drain`; `cargo test -p slicer-wasm-host --test contract -- finalization_legacy_drain_parity`; `cargo test -p slicer-sdk --test finalization_builder_tdd`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- ac16_`; `cargo test -p slicer-sdk --test finalization_builder_tdd -- shared_pair`; `cargo test -p slicer-ir --test ir_invariant_tdd -- shared_pair`; `cargo test -p slicer-ir`; `cargo test -p slicer-sdk`; `cargo test -p seam-placer`; `cargo test -p seam-planner-default`; `cargo test -p infill-linker`; `cargo test -p slicer-runtime --test executor`; `cargo test -p slicer-wasm-host --lib`; `cargo test -p slicer-wasm-host --test contract`; `cargo test -p slicer-wasm-host --test contract -- finalization`; `cargo xtask test --summary --properties --tier routine` (VERDICT: PASS, exit 0); `cargo xtask test --summary --workspace` (VERDICT: PASS, exit 0); `git diff --stat 69210694c1abc7f4aed19a9d0d41cfa5af361c82..5440afb545208f86a16d67682f8e2f473599b41a -- test-properties.toml docs/testing/properties.md`; `git diff --name-only 69210694c1abc7f4aed19a9d0d41cfa5af361c82..5440afb545208f86a16d67682f8e2f473599b41a -- crates/slicer-schema/wit/`; `git status --porcelain crates/slicer-schema/wit/`; `rg -q renumber_rows_for_insert docs/02_ir_schemas.md`; `rg -q points_with_wall_counts docs/02_ir_schemas.md`; `rg -q 'EntitySpeedProfile::validate_for' docs/02_ir_schemas.md`; `rg -q 'layer_index::find_slice' docs/02_ir_schemas.md`; `rg -q 'EntitySpeedProfile::validate_for' docs/05_module_sdk.md`; `rg -q 'resolved against the pre-insert' docs/05_module_sdk.md`; `rg -q rust-audit-remediation_11_layer-and-parallel-vec-invariants docs/adr/0052-per-point-speed-factor-contract.md`; `git diff --check 69210694c1abc7f4aed19a9d0d41cfa5af361c82..5440afb545208f86a16d67682f8e2f473599b41a` |
| 14 | INC-04, DUP-01, M-01, BUG-04, BUG-14, MX-005, INV-03 | 379ba7be5eb391175e746ec7118bf8dcfc9f166f | `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-deviations --check`; `cargo xtask gen-config-docs --check`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-ir --test paint_semantic_keys_tdd`; `cargo test -p slicer-macros --test all_worlds_glue_tdd`; `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd`; `cargo test -p slicer-wasm-host --test contract`; `cargo test -p slicer-runtime --test paint_semantic_key_ssot_tdd`; `cargo test -p slicer-runtime --test integration -- region_mapping_paint_semantic`; `cargo test -p slicer-runtime --test e2e -- cube_painted_overrides`; `cargo test -p slicer-scheduler --test scheduler_integration`; `cargo test -p tree-support-planner`; `cargo test -p pnp-cli --test config_scope_ingestion_visual_debug_tdd`; `cargo check -p pnp-cli --all-targets`; `cargo test -p slicer-ir --test paint_semantic_keys_tdd -- builtin_key_registry_round_trips`; `cargo test -p slicer-ir --test paint_semantic_keys_tdd -- custom_rejects_a_builtin_key`; `cargo test -p slicer-ir --test paint_semantic_keys_tdd -- serde_decode_rejects_a_builtin_key_collision`; `cargo test -p slicer-ir --test paint_semantic_keys_tdd -- from_builtin_key_accepts_only_the_registry_spelling`; `cargo test -p slicer-runtime --test paint_semantic_key_ssot_tdd -- every_mapping_agrees_with_the_registry`; `cargo test -p slicer-wasm-host --test contract -- paint_layer_view_uses_the_registry_key`; `cargo test -p slicer-wasm-host --test contract -- get_regions_resolves_the_registry_key_without_leaking`; `cargo test -p slicer-runtime --test e2e -- paint_config_key_matches_the_registry_spelling`; `cargo test -p slicer-core --features host-algos --test algo_region_mapping_tdd -- region_mapping_paint_scan`; `cargo test -p slicer-scheduler --test scheduler_integration -- config_resolution_paint_semantic_tdd::resolves_paint_config_namespace`; `cargo test -p slicer-scheduler --test scheduler_integration -- config_resolution_paint_semantic_tdd::unknown_semantic_warns_then_ignores`; `cargo test -p slicer-scheduler --test scheduler_integration -- present_builtin_semantics_emit_no_unknown_warnings`; `cargo test -p tree-support-planner --test paint_semantic_key_tdd -- legacy_mesh_fallback_honours_the_registry_key`; `cargo test -p tree-support-planner --test paint_semantic_key_tdd -- enforcer_contact_layer_index_comes_from_facet_z`; `cargo test -p slicer-wasm-host --test contract -- native_slice_region_view_degrades_custom_chain_and_annotations`; `cargo test -p slicer-wasm-host --test contract -- native_support_analysis_view_degrades_custom_source_chain`; `cargo test -p slicer-runtime --test integration -- region_overlap_applies_override`; `cargo test -p slicer-wasm-host --test contract -- convert_paint_semantic_rejects_a_builtin_key_collision`; `cargo test -p tree-support-planner --test paint_semantic_key_tdd -- hyphenated_and_pascal_keys_are_not_aliases`; `cargo test -p slicer-macros --test all_worlds_glue_tdd -- macro_generated_paint_semantic_converters_reject_a_builtin_key`; `cargo xtask test --summary --properties --tier routine` (VERDICT: PASS, exit 0); `cargo test -p xtask --bin xtask -- properties::executor::tests::property_scad_supervision_covers_generation_shrink_and_descendants --exact --nocapture` (lane=scad targets=56 status=0); `cargo xtask test --summary --workspace --no-fail-fast` (VERDICT: PASS, exit 0; outer xtask 282/282); `git diff --check 5376fa5519880044a4ee5cd57c57d5c93d6568d4..379ba7be5eb391175e746ec7118bf8dcfc9f166f` |
| 15 | SM-01, SM-02, SM-03, SM-04, SM-05, SM-06, SM-07, X-SM-01 | 8739c0c688369525aeb2cbe29635a74ec486ae84 | `cargo test -p slicer-core --features host-algos --test bridge_over_infill_tdd`; `cargo test -p slicer-runtime --test contract -- region_preparation_sharing`; `cargo test -p slicer-sdk --features test --lib -- layer_collection_view`; `cargo test -p slicer-sdk --features test --test layer_module_tdd`; `cargo test -p slicer-sdk --features test --test preparation_configuration_tdd`; `cargo test -p slicer-wasm-host --lib -- preparation_store`; `cargo test -p slicer-wasm-host --features preparation-test-fixtures --lib -- preparation_host`; `cargo test -p slicer-runtime --test unit -- layer_arena`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-fmt`; `cargo xtask gen-config-docs --check`; `cargo xtask check-deviations --check`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p slicer-wasm-host --features preparation-test-fixtures --test contract`; `cargo test -p slicer-runtime --test executor -- duplicate_anchored_proposal_is_rejected_and_commits_nothing`; `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask test --summary --workspace` (live exit 0, console VERDICT: PASS; intentional xtask output-fixture parse caveat preserved in closing evidence); `rg -q 'two independent at-most-once channels' docs/05_module_sdk.md`; `rg -q 'implicit empty-configuration check is provisional' docs/05_module_sdk.md`; `rg -q 'PreparationPhase' docs/01_system_architecture.md`; `rg -q '^### Preparation phase' CONTEXT.md`; `git diff --check 410e045cb073420100477d694238d19ae9e2d470..8739c0c688369525aeb2cbe29635a74ec486ae84` |
| 13 | LLM-02 | 963158676dfee2faa734a6ec8f0c4f1244391bf4 | `cargo test -p slicer-core --test aabb_tree_tdd`; `cargo test -p slicer-core --lib aabb_tree`; `cargo test -p slicer-core --features property_testing,host-algos --test property_geometry_controls`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-fmt`; `cargo xtask gen-config-docs --check`; `cargo xtask check-deviations --check`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo xtask test --summary --properties --property H-MESH-QUERY --tier routine`; `cargo xtask test --summary --properties --property H-MESH-BVH --tier routine`; `cargo xtask test --summary --properties --property H-MESH-BVH --tier extended`; `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask test --summary --workspace` (live exit 0, console VERDICT: PASS; intentional xtask output-fixture parse caveat preserved in closing evidence); `rg -q 'id = "H-MESH-BVH"' test-properties.toml`; `rg -q '^## H-MESH-BVH$' docs/testing/properties.md`; `rg -q 'raycast_all_hits_reference' docs/adr/0079-aabb-tree-bvh-acceleration.md`; `rg -q 'H-MESH-BVH' docs/testing/proptest-rollout-evidence.md docs/testing/proptest-geometry-evidence.md`; `git diff --check 2222e5e1508f38c4a0c5b772ae1e5227f89f3a15..963158676dfee2faa734a6ec8f0c4f1244391bf4` |
| 16 | X-SM-02, M-07, MX-009 | 3c7ce9f327423284741862fc0896d2a12fe3b589 | `cargo test -p tree-support-planner --lib -- propagate_down_retires_the_roof_depth_with_the_last_pending_layer`; `cargo test -p tree-support-planner --lib -- merge_pairs_a_live_roof_depth_and_drops_a_ticked_out_one`; `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- recover_pending_branch_roofs_stops_at_the_first_element_without_pending_recovery`; `cargo test -p tree-support-planner --lib -- set_points_on_areas_marks_reached_without_resurrecting_a_tombstone`; `cargo test -p tree-support-planner --lib -- merge_resets_the_propagation_outcome_to_regular`; `cargo test -p tree-support-planner --test organic_tree_engine_tdd -- extract_trees_is_a_read_that_repeats`; `cargo test -p part-cooling --test part_cooling_tdd -- two_overhang_runs_on_one_layer_reuse_the_cached_event_speed`; `cargo test -p slicer-gcode --test by_object_emission_tdd -- row_level_fan_annotations_reach_every_instance`; `cargo test -p slicer-gcode --test by_object_emission_tdd -- bridge_fan_bump_is_not_copied_across_instances`; `cargo test -p part-cooling --test part_cooling_tdd -- zero_base_speed_restore_stays_a_raw_m106_s0`; `cargo test -p tree-support-planner --lib -- zero_pending_layers_arm_nothing`; `cargo test -p tree-support-planner`; `cargo test -p part-cooling`; `cargo test -p slicer-gcode --test by_object_emission_tdd`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask check-fmt`; `cargo xtask check-deviations`; `cargo xtask check-deviations --check`; `cargo xtask gen-config-docs --check`; `cargo check -p pnp-cli --features integrated-tree-support-planner,integrated-part-cooling --all-targets`; `cargo xtask build-guests`; `cargo xtask build-guests --check`; `cargo test -p pnp-cli --test visual_debug_organic_tree_tdd`; `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo xtask test --summary --workspace` (live exit 0, console VERDICT: PASS; intentional xtask output-fixture parse caveat preserved in closing evidence); `rg -q 'rust-audit-remediation_16_module-state-machines' docs/DEVIATION_LOG.md`; `rg -q 'filed at packet 16 preflight' docs/DEVIATION_LOG.md`; `git diff --check 1b467c7f688e9f591d8f7f3b28b81108d0487a2b..3c7ce9f327423284741862fc0896d2a12fe3b589` |
