# Property-testing evidence: runtime dispatch, selection authority, modifier transactions and fill partition

Packet: `proptest-openrscad_08_pbt-runtime`. This document is the execution evidence surface for
the four H-RUNTIME records packet 08 measured (`H-RUNTIME-DISPATCH`, `H-RUNTIME-SELECTION`,
`H-RUNTIME-MODIFIERS`, `H-RUNTIME-PARTITION`) and the G-FAMILY evidence surface those records
support. Packet `rust-audit-remediation_02` step 3 added a fifth H-RUNTIME record,
`H-RUNTIME-TOOL-DOMINANCE`; its rows below are this packet's own pilot measurements (archived
under `target/evidence/step-3-*.log` with per-run `context.json` under
`target/property-testing/<run-token>/H-RUNTIME-TOOL-DOMINANCE/`), and packet 08's lane labels are
restated as the measured set they name rather than the present record set.
It mirrors the structure of the scheduler evidence file and records provenance, the
pre-implementation baseline, compile and execution measurements, independent oracle models, the
defect and regression ledger, the Windows delivery obligation, rejected-call and shrink status,
and the packet checks.

Seeds are diagnostic artifacts: committed regression history is a named concrete input, never a
seed. Every number below comes from an archived log under `target/evidence/` and from the per-run
`context.json` under `target/property-testing/<run-token>/<ID>/`; none is inferred.

## Provenance

- The local measurements were taken across the packet's implementation checkpoints: the per-run
  `context.json` files span revisions `599c1362`, `96794b60` and `f9d6163c`, and each records its
  own `source_revision`, `dirty_paths`, `source_state_digest`, `cargo_target_dir` and
  `completion_eligible`. The reviewed code is `9c7e059e00449daee42b780f58362f198a473cce`
  (short `9c7e059e`); the reviewer's final-tree extended rerun context is
  `target/property-testing/92640c8f023f4816109d79cbb1284c6f/` and lists only the two documentation
  paths as dirty. The per-run contexts are authoritative for what each measurement actually
  measured; this document does not freeze a revision or dirty-path count that an amend or squash
  would invalidate.
- Toolchain: `rustc 1.96.0 (ac68faa20 2026-05-25)` and
  `cargo 1.96.0 (30a34c682 2026-05-25)` on a Windows host.
- Proptest `1.11.0` (`Cargo.lock`), chacha RNG, `isolation = "in_process"`, `timeout_ms = 0`,
  zero local/global/flat-map rejection budgets.
- `dev` profile; `CARGO_TARGET_DIR` unset, so the default workspace `target/` is used.
- Features: `["slicer-runtime/property_testing"]` plus the `slicer-core/host-algos` union that
  runtime's normal core dependency already requires. All five H-RUNTIME records now carry
  `requires_host_algos = true`, `requires_scad = false` and `generator_version = 1` (packet 08
  measured four; `H-RUNTIME-TOOL-DOMINANCE` joins them with the same flags).
- `cargo xtask build-guests --check` exited `0` (`EXIT_FRESH`) before the guest-dependent
  baselines and before every property lane below, so no guest-staleness explanation is available
  for any runtime result here.

## Existing baseline (pre-implementation)

These owner tests were captured before the H-RUNTIME additions. Logs are archived under
`target/evidence/`; the command column is the exact invocation.

| Command | Result |
|---|---|
| `cargo test -p slicer-runtime --test executor -- modifier_region_split_tdd --nocapture` | 15 passed, 0 failed, 223 filtered out |
| `cargo xtask test --summary -p slicer-runtime --test executor -- shared_selection_runtime_tdd --nocapture` | PASS, 2 passed, 0 failed, 236 filtered out |
| `cargo xtask test --summary -p slicer-runtime --test executor -- source_identity_repair_tdd --nocapture` | PASS, 4 passed, 0 failed, 234 filtered out, 4.48s |
| `cargo xtask test --summary -p slicer-runtime --test executor -- apply_commit_regression_tdd --nocapture` | PASS, 3 passed, 0 failed |
| `cargo test -p slicer-wasm-host --lib -- selection::tests --nocapture` | 2 passed, 0 failed, 95 filtered out |
| `cargo test -p slicer-runtime --test unit -- blackboard_layer_arena_tdd --nocapture` | 9 passed, 0 failed, 85 filtered out |
| `cargo test -p slicer-sdk --features property_testing --test property_domain_contracts -- --nocapture` | 11 passed, 0 failed |

`modifier_region_split_tdd` is the pure modifier baseline; `shared_selection_runtime_tdd`,
`source_identity_repair_tdd` and `apply_commit_regression_tdd` are the real executor/guest
regressions and were routed through the xtask freshness gate. `selection::tests` is the pure
helper baseline and `blackboard_layer_arena_tdd` is the runtime arena baseline.

The same modifier baseline was re-run after the packet's production fix:
`15 passed, 0 failed, 223 filtered out` (`target/evidence/step4-modifier-baseline.log`), so the
focused rollback change did not move the existing partition behavior.

## Compile and execution measurements

Compilation and execution are separate measurements. Compile is measured per Cargo target: the two
integration records share `property_runtime`, and the two lib records share the `slicer_runtime`
libtest binary. A profile tier does not change compilation. Both were measured after
`cargo clean -p slicer-runtime` with warm dependency artifacts and the timing captured in the log
itself: `property_runtime` **20.637 s**
(`target/evidence/step7-compile-property-runtime.log`,
`COMPILE_TEST_WALL_SECONDS=20.637`), `slicer_runtime` libtest **15.068 s**
(`target/evidence/step7-compile-lib.log`, `COMPILE_LIB_WALL_SECONDS=15.068`).

Execution is libtest wall from the archived runs with the final shrink audits enabled. The routine
and extended columns are fresh-seed runs; the replay column is `--tier routine --seed 37`.

| Record | Compile (target) | Routine (64 cases) | Extended (512 cases) | Retained-seed replay (routine, seed 37) |
|---|---|---:|---:|---:|
| `H-RUNTIME-DISPATCH` | `property_runtime` 20.637 s | 0.54 s | 0.74 s | 0.55 s |
| `H-RUNTIME-SELECTION` | `property_runtime` 20.637 s | 2.19 s | 2.79 s | 2.15 s |
| `H-RUNTIME-MODIFIERS` | `slicer_runtime` lib 15.068 s | 22.31 s | 64.46 s | 20.97 s |
| `H-RUNTIME-PARTITION` | `slicer_runtime` lib 15.068 s | 13.79 s | 48.07 s | 13.31 s |
| `H-RUNTIME-TOOL-DOMINANCE` | `slicer_runtime` lib (shared target — this packet took no separate clean-compile measurement; the pilot's whole-command wall below includes the first `property_testing` compile) | 0.03 s | 0.26 s | 0.03 s |

The four rows above are packet 08's measurements and are left as measured. The
`H-RUNTIME-TOOL-DOMINANCE` row is packet `rust-audit-remediation_02` step 3's own pilot: libtest
walls from `target/evidence/step-3-pilot-routine.log` (0.03 s) and
`target/evidence/step-3-pilot-extended.log` (0.26 s), run tokens
`e887f89d77171bdda858297c593248ed` (routine, seed 14325363317099086777) and
`2322c220cc21a1a94ad88e0c2d16fbb6` (extended, seed 1511610485501376837), each with its per-run
`context.json` under `target/property-testing/<run-token>/H-RUNTIME-TOOL-DOMINANCE/`; the seed-37
replay is `target/evidence/step-7-replay-seed37.log` (`VERDICT: PASS`, libtest wall 0.03 s).

Whole-lane wall (xtask preflights, discovery, execution, summary; the `WALL_SECONDS` line is in
each archived log):

| Lane | Wall | Log |
|---|---:|---|
| four-record routine (packet 08's measured set) | 57.144 s | `target/evidence/step7-routine-all.log` |
| four-record extended (packet 08's measured set) | 133.735 s | `target/evidence/step7-extended-all.log` |
| four-record routine, `--seed 37` (packet 08's measured set) | 55.524 s | `target/evidence/step7-routine-seed37.log` |
| combined `--properties --tier routine` (all 19 records — packet 08's registry at the time) | 72.966 s | `target/evidence/step7-incremental-routine.log` |
| packet 02 single-record routine (`H-RUNTIME-TOOL-DOMINANCE`; whole xtask command incl. preflights and the first `property_testing` compile) | 79.583 s | `target/evidence/step-3-pilot-routine.log` |
| packet 02 single-record extended (`H-RUNTIME-TOOL-DOMINANCE`; whole xtask command incl. preflights) | 98.472 s | `target/evidence/step-3-pilot-extended.log` |
| packet 02 single-record routine replay, `--seed 37` (`H-RUNTIME-TOOL-DOMINANCE`; incl. a pnp_cli rebuild and recompile) | 278.750 s | `target/evidence/step-7-replay-seed37.log` |
| packet 02 combined `--properties --tier routine` (all 90 core-lane records on the present 94-record registry) | 357.919 s — **FAIL** (exit 101), see the note below | `target/evidence/step-7-combined-routine.log` |

**Packet 02 combined-lane result (2026-12-17).** The re-run executed all 90 core-lane record
invocations: 88 printed `test result: ok` and two packet-16 slicer-gcode records failed — `H-GCODE-FEEDRATE`
(`proptest_feedrate_resolution`, its deterministic witnesses) and `H-GCODE-EMIT`
(`proptest_emission_state_sequence`: `command 8: Move f Some(30000.0) does not match the feedrate
oracle Some(19500.0)`, reproduced identically on an independent re-run,
`target/evidence/step-7-diag-hgcode-emit.log`). Attribution: `git log 847ead9f..HEAD` lists only
this packet's six step commits, and `git diff 847ead9f..HEAD` is empty for `crates/slicer-gcode`,
`crates/slicer-ir`, `crates/slicer-config`, `crates/slicer-schema`, `crates/slicer-helpers`,
`crates/slicer-sdk` and `Cargo.lock` — the SUT, the oracle and the lockfile are byte-identical to
this packet's base, so the failure pre-dates this packet and is out of its scope (owner: packet
16's H-GCODE records). It is recorded here rather than fixed: this packet's goal names four
specific defects and none of them is a slicer-gcode feedrate defect. `H-RUNTIME-TOOL-DOMINANCE`
itself passed inside the combined lane, and its census registration was clean
(`property_census: lane=core targets=52 status=0`).

The combined routine lane is the CI selection check: it discovered and executed all four H-RUNTIME
records dynamically, plus the fifteen pre-existing records, and printed `VERDICT: PASS` (packet
08's run). Packet `rust-audit-remediation_02` step 7 re-ran the same command on the present
90-core-record registry: `H-RUNTIME-TOOL-DOMINANCE` passed and its census registration was clean,
but the lane overall printed `VERDICT: FAIL` on the two pre-existing slicer-gcode records
detailed in the note below — see the lane table above and
`target/evidence/step-7-combined-routine.log`). The
`properties-windows` CI job runs exactly this command
(`cargo xtask test --summary --properties --tier routine`), so the local Windows execution below
is the job command; the hosted job outcome is a separate delivery item, not a substitute for it.

The registry-backed invocation is
`cargo xtask test --summary --properties --property <ID> --tier routine|extended`, with
`--seed <u64>` for replay. Lib records run through `--lib --exact <full libtest name>`; integration
records use their `property_runtime` target identity. Exact libtest identities observed:
`proptest_runtime_semantic_dispatch`, `proptest_runtime_selection_authority`,
`region_partition::property_tests::proptest_runtime_modifier_transactions`,
`region_partition::property_tests::proptest_runtime_fill_partition` and (packet
`rust-audit-remediation_02` step 3)
`layer_executor::property_tests::proptest_dominant_tool_index_is_permutation_invariant`.

## Independent models

The shared model file is `crates/slicer-runtime/tests/common/property_runtime_cells.rs`. It is
mounted by both the library submodule `region_partition::property_tests` in
`crates/slicer-runtime/src/region_partition/property_tests.rs` and the integration control target
`crates/slicer-runtime/tests/property_runtime_contracts.rs`, so the generative bodies and the
deterministic controls use one cell model rather than two divergent copies.

### H-RUNTIME-DISPATCH

The oracle is an independent set-intersection predicate over the declared semantic names and the
ordered `variant_chain` of every region. It recomputes `declared.is_empty() || slice.is_none() ||
any chain semantic in declared` directly; it does not call `paint_allows_layer`, and it does not
short-circuit through the same boolean expression order as the SUT. The SUT cannot certify itself
because the whole contract is which of the three clauses fires and whether the per `(module, layer)`
selection keeps every candidate region rather than filtering to matching regions. The property
also drives the real runtime publication seam for a neutral `Layer::SlicePostProcess` binding and
observes `invoke` and the full target table.

### H-RUNTIME-SELECTION

The oracle builds an exact-key authority table from the generated `RegionMapIR` entries and source
regions, recomputing the map-space address from the written rule rather than calling
`region_map_key_for_sliced_region`. It derives the expected `(invoke, config marker, ordered
target keys)` table and the expected `SelectionError`/publication outcome, including map insertion
permutations and `Arc` identity on duplicate publication. The SUT is the thing that builds the map
and caches configs, so using its own builder as the oracle would make every authority defect
invisible.

### H-RUNTIME-MODIFIERS

The oracle is a first-owner cell partition: every elementary cell is assigned to the earliest
intersecting footprint for its object, or to the parent remainder, and ownership/conservation is
checked from those labels. It never calls the private splitter, the raw wrapper, the public prepass
or Clipper differences to derive ownership, because those are the operations under test. Metadata,
annotation clearing, namespace decoding and internal-bridge angle association are checked against
the same labels and the generated index alignment.

### H-RUNTIME-PARTITION

The oracle is a conditional cell-label model: `point_in_region` independently classifies each cell
against the donor `infill_areas`, the slice-region polygons and each original role carrier, then
applies `bridge > bottom > top > sparse` over `W` for nonempty `W`, assigns no role for empty `W`
with walls, and applies the original-bridge/top-minus-bridge fallback for empty `W` without walls.
The conditional empty-W/no-wall fallback versus the nonempty-inset clipping rule is checked as
written. Using a Clipper Boolean result as the oracle would assume the SUT's partition arithmetic;
using the SUT's own role polygons as the expectation would make precedence errors self-consistent.

### H-RUNTIME-TOOL-DOMINANCE

Packet `rust-audit-remediation_02` step 3 (`crates/slicer-runtime/src/layer_executor/property_tests.rs`).
The oracle is an independent `BTreeMap` fold over the drawn flag multiset: it counts per-tool
occurrences, finds the maximum count first, and then takes the smallest tool among those reaching
it — deliberately not production's single `max_by_key` pass — and it never calls
`dominant_tool_index`. Per case the checker asserts oracle equality, membership of the returned
tool in the input (`None` only when no flag carries a tool), permutation invariance across the
drawn shuffle sequence (deterministic splitmix64 Fisher-Yates, so a retained case reproduces its
exact shuffles), the tie control (when the maximum count is shared by two or more tools the answer
must be the lowest tied index and never the highest, with a `ties_seen > 0` non-vacuity assert),
and the mutation control (changing one flag's tool so a different tool strictly wins must move the
answer to the new maximum; `incumbent != challenger` by construction, so no rejection budget is
ever consumed). Using the production function as its own oracle would make every tie-break
defect invisible, which is why the fold takes the maximum first and the minimum tool second.

### Shrink audits

Packet 08's four records each have one fixed-seed (`0x5eed_c0de`) `simplify()` audit that builds
the same strategy the registry entrypoint uses and runs the same case checker (`H-RUNTIME-TOOL-DOMINANCE`
has no fixed-seed `simplify()` audit; its shrinking is pinned by the committed registry profile —
`max_shrink_iters` 64/128 — and by the tie and mutation controls, which are deterministic and
`no_shrink`-shaped). Every packet-08 audit requires its structural
witness tags to be reached and at least one simplification to occur; the audit walks at most 128
trees and 64 simplification steps, so a run at the cap is never described as minimal.

| Record | Structural tags required per tree / all observed | Checker re-run |
|---|---|---|
| `H-RUNTIME-DISPATCH` | 6 modes / 6 | generated and every simplified tree |
| `H-RUNTIME-SELECTION` | 2 modes (`negative` both ways) / 2 | generated and every simplified tree |
| `H-RUNTIME-MODIFIERS` | 8 (4 modes, holed, empty footprint, later-footprint overlap, role-precedence overlap) / all 25 observed | generated and final simplified tree at the audit cap |
| `H-RUNTIME-PARTITION` | 2 (nonempty effective inset, role-precedence overlap) / all 11 observed | generated and final simplified tree at the audit cap |

The dispatch and selection audits re-run the full case checker on every simplified tree. The
modifier and partition checker stages a real arena per call (~23 ms in the debug test profile), so
those two audits re-run it on the generated tree and on the final simplified tree at the audit cap;
the required tag set is asserted at every step. The rejection witnesses (full-identity collision,
unencodable parent, later-failure rollback) are generated modifier modes whose construction is
literal and `no_shrink`, so their tags cannot be simplified away; the fatal staging cases remain
deterministic control inputs and have no shrink interaction.

## Defect and regression ledger

| Finding | Kind (SUT defect / generator-oracle / none) | Named regression | Status |
|---|---|---|---|
| `sync_perimeter_infill_areas_into_slice` took the staged slice through `take_slice` and then propagated `split_modifier_footprints(...)?` before `set_slice`, so a rejected modifier split left `arena.slice()` as `None`. | SUT defect (confirmed, fixed) | `runtime_modifier_collision_restores_taken_slice` | Reproduced pre-fix (`regression: the hook took the staged SliceIR and returned the split error without re-staging it, leaving the arena without a layer`, `target/evidence/step4-regression-prefix.log`), fixed by running role sync and the split on a working copy and re-staging the entry-state slice on any rejection, regression green post-fix (`target/evidence/step4-regression-postfix.log`). |
| Dispatch property expectation reversed the original keys instead of deriving ids from the permuted committed slice, so the fixture's own order permutation failed. | generator-oracle (test bug) | none (test-local) | Corrected in the test; the production predicate matched the independent model on both orders. |
| Selection fixture could generate the same full source identity on two same-parity layers (same object, same empty-chain ordinary id), violating the packet's uniqueness precondition. | generator-oracle (test bug) | none (test-local) | Corrected by layer-qualifying the generated source ids; the uniqueness precondition is now true by construction. |
| The modifier valid domain could draw two identical footprints for one object, which is a real identity collision, so a `Valid` tag could construct `LaterFailure`. | generator-oracle (test bug) | none (test-local) | The domain now deduplicates nonempty footprints by `(object, prospective id)` and keeps the overlap witness with a fixed fallback rectangle; extended 512-case runs pass. |
| The modifier role-precedence tag was derived from independently drawn carrier cells, so an accidental overlap could disappear during shrinking; a hole-crossing footprint also made the carrier model subtract only parent-claimed cells. | generator-oracle (test bug) | none (test-local) | The tag now requires the structural `no_shrink` bit and its geometric consequence; carrier splitting models the raw footprint (as the kernel does), while child `polygons` model parent-claimed cells. The shrink audit and extended runs are green. |
| No other SUT defect, generator/oracle mistake or `none` disposition was confirmed. | none | none | The conditional partition table matched the inspected production branches on every generated and deterministic witness; no assertion was weakened and no domain was narrowed to obtain a pass. |

## Windows CI delivery

The required foundation `properties-windows` job runs
`cargo xtask test --summary --properties --tier routine` on a Windows runner. That exact command
was executed locally on this Windows host and passed all nineteen registered records (packet 08's
registry at the time — the present registry holds more; see the header note), including the
two library identities `region_partition::property_tests::proptest_runtime_modifier_transactions`
and `region_partition::property_tests::proptest_runtime_fill_partition`
(`target/evidence/step7-incremental-routine-full.log`, 72.966 s wall).

The hosted delivery is recorded. Workflow run
<https://github.com/AdelinoGP/pinch_n_print_cli/actions/runs/43629202926> (CI, head
`9c7e059e00449daee42b780f58362f198a473cce`) concluded `success` with all nine jobs green. The
`Properties (Windows)` job
<https://github.com/AdelinoGP/pinch_n_print_cli/actions/runs/43629202926/job/132551819057> passed in
13m57s and ran the dynamic routine selector, so the four H-RUNTIME records and both lib identities
were selected and executed on a hosted Windows runner. A routine run that omits the lib targets is
not delivery, and registry-only or compile-only evidence is not a substitute. Packet #17 audits the
delivery; the per-ID accepted counts remain the local Windows measurements above, because the
hosted summary does not echo per-record IDs. The preceding run
<https://github.com/AdelinoGP/pinch_n_print_cli/actions/runs/43628720540> failed only the `Format`
job on the same code before the POSIX-portable `#[path]` mount fix; it is retained here as the
reason for that fix, not as delivery evidence.

## Rejected calls, shrinking and exhaustion

Every measured run recorded its controller `PNP_PROPERTY_EVENT` begin/end pair, accepted cases,
rejected test calls, `call_counts_complete` and `shrink_completed`. Observed:

| Lane | Accepted cases | Rejected test calls | `call_counts_complete` | `shrink_completed` |
|---|---|---|---|---|
| routine, all four (packet 08's measured set) | 64 each | 0 each | `true` each | `null` each |
| extended, all four (packet 08's measured set) | 512 each | 0 each | `true` each | `null` each |
| routine seed 37, all four (packet 08's measured set) | 64 each | 0 each | `true` each | `null` each |
| combined routine (19 records — packet 08's registry at the time) | 64 each | 0 each | `true` each | `null` each |
| packet 02 routine (`H-RUNTIME-TOOL-DOMINANCE`, run token `e887f89d…`) | 64 | 0 | `true` | `null` |
| packet 02 extended (`H-RUNTIME-TOOL-DOMINANCE`, run token `2322c220…`) | 512 | 0 | `true` | `null` |

Logs: `target/evidence/step7-routine-all-full.log`, `step7-extended-all-full.log`,
`step7-routine-seed37-full.log`, `step7-incremental-routine-full.log` (packet 08's four-record and
combined lanes) and `target/evidence/step-3-pilot-routine-full.log`,
`step-3-pilot-extended-full.log` (packet 02's `H-RUNTIME-TOOL-DOMINANCE` lanes; the
`PNP_PROPERTY_EVENT` end lines carry `accepted_cases` 64/512, `rejected_test_calls` 0,
`call_counts_complete` true, `shrink_completed` null, `outcome` passed).

- Accepted cases equal the committed profile case count, so every required case ran.
- The committed rejection budgets are zero and every generator is total; a nonzero rejection count
  would signal a generator change and must abort as `exhausted`, not consume budget silently.
- `call_counts_complete = true` on every run; an incomplete call journal is a failure.
- `shrink_completed = null` for passing runs: Proptest 1.11 cannot report whether shrinking reached
  a limit, so no retained case is claimed minimal. Shrinking is pinned structurally by the shrink
  audits above (mode tags, same checker, nonzero simplifications).
- Exhaustion is an explicit failed/exhausted diagnostic, never a pass. Zero execution (no case
  observed) is a failure even if the process exits cleanly.

## Checks

Both packet checks are expected to PASS:

```text
rg -n 'G-FAMILY|Windows|source_revision|H-RUNTIME|rollback' docs/testing/proptest-runtime-evidence.md
rg -n '^## H-RUNTIME-|paint_allows_layer|transaction|empty.*inset' docs/testing/properties.md
```

The first check resolves the G-FAMILY purpose, the Windows delivery obligation, the
`source_revision` provenance token, every H-RUNTIME table row (including packet 02's
`H-RUNTIME-TOOL-DOMINANCE` rows) and the hook-local `rollback` ledger row. The second resolves all
five H-RUNTIME charter headings (packet 08's four plus `H-RUNTIME-TOOL-DOMINANCE`), the
`paint_allows_layer` contract, the transaction paragraphs and the conditional `empty ... inset`
policy statement.
