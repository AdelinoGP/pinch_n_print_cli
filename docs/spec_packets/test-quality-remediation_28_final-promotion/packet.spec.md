---
packet: test-quality-remediation_28_final-promotion
status: draft
backlog_source: docs/specs/test-quality-remediation-plan.md (Packet Queue row #28; task id final/FINAL WAVE; §5.12 FINAL WAVE row; `### Remaining crate waves` Decisions and hold-released bullets; [FWD] items handed to #28 by rows #16, #17, #18, #20, #25, #26)
---

# Test-quality remediation final wave: census, parity check, scanner scope, enforce mode

## Goal

The test-quality gate runs in enforce mode (`TEST_QUALITY_ENFORCED == true`) over a scan scope that now includes `modules/core-modules/**` and `xtask/src/**`, with 0 unwaived findings. The whole census file is regenerated from `cargo metadata` and every delta is attributed. A diff against a recorded base SHA shows that rows #15–#27 weakened no canonical parity pin or tolerance. The plan's §7 ledger and header record the program as complete.

## Why

ADR-0065 (`docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`) makes the enforce-mode flip a required deliverable of the program's final wave. Each earlier crate wave had to leave its own crate at 0 report-mode findings. This row turns that floor into a blocking gate, and it closes three program-level obligations no crate wave owns:

- **Census.** §2 says the final packet regenerates the whole census file. The committed file (Wave 0, commit `3e36619b`) has drifted. Measured on 2026-11-28 at HEAD `e213f3c7` (dirty tree), `cargo metadata` gives 406 test targets in 37 members, 74 of them feature-gated. The committed file has 329, 35 and 41. The drift includes the 28 `property_*` targets from the OpenSCAD merge (PR #12), the new `slicer-config` and `slicer-scad` members, and two slicer-core removals made outside this program (`algo_lightning_tdd` in `ea7f5cb4`, `arachne_stitch_chain_junctions_t_to_fix` in `5a6f6afe`). These are ledger facts: Step 2 re-derives them.
- **Parity.** Under the Decisions bullet, #28 adds no parity work. It only verifies that no pin was weakened. The audit's parity table is gone, so the check has to be mechanical: a diff from a recorded base SHA, not prose.
- **Scope gap.** Under the hold-released bullet, #28 must decide on the `collect_enforced_files` gap before it enables enforcement (`xtask/src/check_test_quality.rs`).

## Scope

- In:
  - `xtask/src/check_test_quality.rs`:
    - the `TEST_QUALITY_ENFORCED` flip;
    - widening `collect_enforced_files`;
    - the R1 `assert_eq!` path-self-comparison extension in `TestVisitor::visit_macro`;
    - the new `mod tests` self-tests;
    - the module doc comment.
  - Comment-only `// test-quality:` waivers in `xtask/src/properties/executor.rs` and `xtask/src/test.rs`. Also the report-mode wording in `xtask/src/test.rs` (the preflight comment in `test_command`) and in the `USAGE` text of `xtask/src/main.rs`.
  - Docs that describe report mode or the scan scope: `AGENTS.md` (the "Test-quality gate and authoring standard" paragraph; `cargo xtask sync-agents` regenerates the gitignored `CLAUDE.md` mirror), `docs/22_test_quality.md` §5 (and the §2.3/§2.4 examples if they are now stale), the `CONTEXT.md` **Test-quality gate** entry, and ADR-0065.
  - `docs/specs/test-quality-remediation-census.json`, regenerated whole.
  - In `docs/specs/test-quality-remediation-plan.md`: the header `**Status:**` line, the `| final (PARITY + promotion) |` §7 row, and the queue row #28 `status` cell.
- Out:
  - Any production slicer code.
  - Any test edit outside `xtask/src/**`, with one exception: a residual pure-path R1 self-equality line left behind by rows #15–#27. Step 4 deletes such a line; it never waives it.
  - New parity tests, `vendor/**`, `crates/slicer-wasm-host/test-guests/**`, `modules/community-modules/**`, `.github/workflows/ci.yml`, and every other plan section and packet.

## Depends on

- Rows #15–#27 (`docs/spec_packets/test-quality-remediation_15_ir/` through `docs/spec_packets/test-quality-remediation_27_pnp-cli/`), all `status: draft` at authoring; #16 is in review. Implementation must wait until every one has `status: implemented` and its crate's §7 row is no longer `open`. Step 0 checks both and stops otherwise. This packet consumes no new symbol from them. It consumes their retirements: #18 deletes the five `StepLengthUnit` self-equalities in `crates/slicer-helpers/src/lib.rs` (`smoke_all_types_accessible`), and #24 retires `test_layer_stage_output_equality` (`crates/slicer-runtime/src/layer_executor.rs` `mod tests`). Both are hits of the new R1 extension (Design notes).

## Design notes

### Item dispositions (grounded on HEAD `e213f3c7`)

| Item | Disposition | Evidence / action |
|---|---|---|
| §5.12 FINAL WAVE: PARITY additive strengthening | RESOLVED by decision | The Decisions bullet says #28 adds no parity work; §5.1 PARITY was done by #14. What remains is the non-weakening check (below). |
| §5.12 FINAL WAVE: enforce-mode promotion | FIX | Flip `TEST_QUALITY_ENFORCED` (`xtask/src/check_test_quality.rs`). `test_command` (`xtask/src/test.rs`) passes `!TEST_QUALITY_ENFORCED` as `report`, so the flip makes the preflight blocking with no further code change. |
| §5.12 FINAL WAVE: census reconciliation + ledger closure | FIX | Steps 2 and 7. |
| Wave-A 12 findings | RESOLVED | `cargo xtask check-test-quality --report` on HEAD: `0 finding(s) in 0 file(s)`. |
| Scope gap (hold-released bullet) | FIX: include `modules/core-modules/**` and `xtask/src/**`; exclude `vendor/**` and `crates/*/test-guests/**` | Measured findings below. |
| `property_*` targets (PR #12) | FIX (census) / RESOLVED (scan) | All 28 `property_*` targets in `cargo metadata` have `src_path` under `crates/*/tests/` or `modules/core-modules/*/tests/`, so the gate already scans them; the gate does not consider features. Each one carries `required-features` (`property_testing`, `property_testing_scad`, plus `host-algos` for four slicer-core targets). Only `slicer-sdk/property_testing` is enabled by another member's dependency. The crate-own `property_testing` features are default-off leaves, so `cargo xtask test --workspace` does not execute most of these targets. The registry lane `cargo xtask test --summary --properties --tier routine` does (AGENTS.md). The regenerated census records their exact `required` lists. |
| #18 [FWD] R1 misses `assert_eq!(Path::X, Path::X)` | IN (small rule work) | Below. |
| #20 [FWD] `test_02_facet_class_enum_has_all_variants` | OUT | It binds a variant to a local and then compares the local with the same path (`crates/slicer-sdk/tests/prepass_module_tdd.rs`). A syntactic rule cannot see this without dataflow. It stays review-guided and is recorded in the final §7 row's gap. |
| #17 [FWD] the gate reports 0 on feedrate negatives that run a predicate on hand-built input | OUT | This is §2.1/§2.7 scaffolding, R7 (review-guided) in `docs/22_test_quality.md` §5. No token or AST signature tells "predicate over a test-built value" apart from a legitimate unit test of that predicate, so a rule would either false-positive on ordinary unit tests or be a name heuristic. #17 fixes the instance. The gap goes into the docs/22 §5 calibration note and the final §7 row. |
| #16 [FWD] `eprintln!("SKIP: ...")` + `return` in `threemf_sidecar_classification_tdd.rs` | OUT | R3 matches only a single bare-`return` arm (`bare_return_arm`). Widening R3 to multi-statement arms needs its own false-positive calibration, and fixing the skip is a model-io test edit. Recorded as a remaining gap. |
| #26 [FWD] content-conditional skips, the hand-maintained `GUESTS` roster, the serialized-pool overlap | OUT | These are test or fixture edits in slicer-runtime, outside this packet's tooling surface. Each is recorded in the final §7 row's gap. |
| #25/#26 [FWD] docs/22 §2.3 / §2.4 example refresh | IN (docs) | Step 6 rewords an example only if its named symbol no longer shows the pattern on the post-#27 tree. |

### Scan-scope decision (measured 2026-11-28, HEAD `e213f3c7`, dirty tree)

A path filter outside the current scope cannot measure the gap. `cargo xtask check-test-quality --report xtask/src` and `--report modules/core-modules/lightning-infill/src` both exit `1` through the zero-file guard in `run`. Each tree was therefore mirrored into a scratch workspace under `target/` (a `Cargo.toml` plus `crates/<name>/src/`, which is whole-file scope today) and scanned with the same `target/debug/xtask.exe check-test-quality --report`:

| Tree | `.rs` files | Findings | Decision |
|---|---|---|---|
| Current scope (`crates/*/{tests,benches,src}`, `modules/core-modules/*/tests`) | — | 0 | unchanged |
| `modules/core-modules/*/**` excluding `tests/` (each module's `src/` and `wit-guest/src/`, plus `lightning-infill/feasibility-kernel/src/`) | 101 | 0 | **include** |
| `xtask/src/**` | 19 | 10 findings on 7 distinct lines in 2 files, all R8 | **include**, waive all 7 lines |
| `vendor/**` (`clipper2-rust`, `openrscad` crates) | 44 | 8 R8 in `vendor/clipper2-rust/src/utils/timer.rs` | **exclude**: third-party upstream source. A waiver edit there forks vendored code. |
| `crates/slicer-wasm-host/test-guests/**` | 38 | 0 | **exclude**: no `#[test]` fn or `#[cfg(test)]` module exists there (grep), so no rule has a test scope to judge. |
| `modules/community-modules/**` | 0 | — | **exclude**: it holds no `.rs` file (the tracked `dragon-curve` example is MoonBit `.mbt` plus WIT/TOML/JSON), and real community modules are authored in forks as pinned submodules and never added to this repo (AGENTS.md §Community Modules), so it falls outside the gate's ownership. |

The R8 count is higher than the line count because `TestVisitor::visit_stmt` calls `find_sleep_call` on every enclosing `Stmt::Expr`, so a nested sleep is reported once per nesting level. A waiver suppresses every report on its line. Deduplication is out of scope: it changes counts, not verdicts.

Waiver plan for the 7 xtask lines. Each is a `// test-quality: <reason>` on the sleep line or the line before it:
- `xtask/src/properties/executor.rs`:
  - the `TEST_ASSIGN_DELAY_MS` sleep in `supervise`: a `#[cfg(test)]` fault-injection seam;
  - the 25 ms poll sleep in `supervise`: a production child-process poll loop, not test code;
  - the 1 s sleep in the `property_child_fixture` subprocess fixture (after the `XTASK_PROPERTY_DESCENDANT_PID` line): fixture lifetime;
  - the 100 ms poll sleep in the test helper `descendant_gone`: deadline polling of an external process.
- `xtask/src/test.rs`:
  - the 250 ms sleep in `preflights_overlap_and_preserve_every_outcome`: the overlap interval the test asserts;
  - the 1100 ms and 50 ms sleeps in `pnp_cli_rebuild_closure_always_runs_even_when_binary_is_newer`: filesystem mtime resolution.

Locate each line by its symbol and text, not by a line number. The implementer re-measures at Step 3: a finding set other than these 7 lines is a stop, recorded under `## Deviations`.

Implementation shape: in `collect_enforced_files`, walk every `modules/core-modules/<module>/` directory recursively, skipping any path component named `target`, instead of only `<module>/tests`. Also add `ws.join("xtask/src")`. Both use whole-file mode, the same as `crates/*/src` today. `docs/22_test_quality.md` §5 currently says `src/` files are "scanned for inline test scopes". `collect_enforced_files` actually scans them whole-file, while `check_literals::collect_enforced_files` uses `ScanMode::CfgTestOnly`. Step 6 corrects the doc to what the code does; it does not narrow the scan.

### R1 extension (#18 [FWD])

`TestVisitor::scan_tokens` matches only the 4-token `ident == ident` window. `assert_eq!(a, b)` has no `==` token, so neither `assert_eq!(x, x)` nor `assert_eq!(Path::X, Path::X)` is flagged. Add to `TestVisitor::visit_macro`: when the macro name is `assert_eq` or `debug_assert_eq`, parse `mac.tokens` as comma-separated `syn::Expr`s (`Punctuated::<Expr, Token![,]>::parse_terminated`). Flag R1 when the first two are both `Expr::Path` with `qself == None`, every segment has `PathArguments::None`, and the segment ident sequences are equal. Calls, method calls, fields and literals are deliberately not matched. `assert_eq!(run_once(), run_once())` and `assert_eq!(allocate(16), allocate(16))` are determinism pins and must stay unflagged. xtask has no `quote` dependency, so compare idents, not token strings.

Measured with a text probe over the widened scope (2026-11-28): six pure-path hits, all owned by earlier rows. Five are `StepLengthUnit::*` in `crates/slicer-helpers/src/lib.rs` (#18 deletes them) and one is `LayerStageOutput::Success` in `crates/slicer-runtime/src/layer_executor.rs` (#24 retires the test). The expected post-#27 count is 0. R1 allows no waiver, so a residual hit is deleted (Scope).

### Parity non-weakening check

- Base SHA: `e213f3c7`. It was master HEAD at authoring; every row #15–#27 was `draft`, so all of their implementation commits come after it. Step 0 re-verifies `git merge-base --is-ancestor e213f3c7 HEAD`.
- Line check: two kinds of removed line are collected. In parity-family files, every removed line counts, with no token filter, so exact pins without a tolerance word (for example `== 21` junctions) are caught. In all other test-bearing files, a removed line counts when it carries a widened tolerance/parity token (`eps`, `tol`, `[0-9]e-[0-9]`, `abs_diff_eq`, `approx`, `abs() <`/`>`, `canonical`, `orca`, `parity`, …). Lines re-added verbatim anywhere in the same diff are then subtracted, so moves and merges cancel out and what remains is every pin that changed or vanished. The diff covers committed trees only, so Step 0 requires `git status --short -- crates modules xtask` to be empty.
- Roster check: `#[test]` fn names in parity-family files (`crates/*/tests/**/arachne_*.rs`, and `*parity*`/`*oracle*`/`*canonical*` files under `crates/**` and `modules/core-modules/*/tests/**`) at the base, minus those at HEAD. At `e213f3c7` these globs match 82 files (32,535 lines) and 278 test fns. The widened token matches 10,790 base lines across the test-bearing trees.
- Every residual line or fn gets one verdict: `moved` (with its new home), `strengthened` (new value or form quoted), `retired-with-survivor` (survivor named from the owning packet's survivor map), or `non-TQR` (commit named with `git log -S`). A `weakened` verdict, or a loosened tolerance from any commit, is a stop. It is raised to the user and never fixed here.
- Commands are in Step 1. Results go into two tables, `### Parity line verdicts` and `### Parity fn verdicts`, in a `## Closure evidence` section appended to this file.

### Invariants

- The gate's zero-file guard and every existing self-test stay. No rule is narrowed, and no existing waiver is reworded.
- No `// test-quality:` waiver is added outside `xtask/src/**`.
- Canonical parity supremacy: no tolerance or pin changes in this packet.

## Acceptance criteria

All commands run from the workspace root after `set -o pipefail; mkdir -p target`.

- **AC-1** Step 0 found every row #15–#27 `status: implemented` (in its packet dir, or in its `_OLD` digest if archived), no §7 crate row `open`, and a clean diffed tree.
  - `for n in $(seq 15 27); do f=$(ls docs/spec_packets/test-quality-remediation_${n}_*/packet.spec.md docs/spec_packets/_OLD/test-quality-remediation_${n}_*.md 2>/dev/null | head -1); { [ -n "$f" ] && rg -q '^status: implemented$' "$f"; } || echo "NOT DONE $n"; done` prints nothing.
  - `! rg -n '^\| (ir|model-io|gcode|helpers|schema|macros|sdk|scheduler|wasm-host|runtime|cli) \| open' docs/specs/test-quality-remediation-plan.md` succeeds.
  - `git status --short -- crates modules xtask` prints nothing.
- **AC-2** `xtask/src/check_test_quality.rs` declares `pub(crate) const TEST_QUALITY_ENFORCED: bool = true;`, and the new self-test `enforce_mode_fails_on_unwaived_finding_and_report_mode_does_not` passes. It builds a workspace containing one unwaived `assert!(true)` and asserts `run(ws, false, &[]) == 1` and `run(ws, true, &[]) == 0`. `cargo test -p xtask -- --exact check_test_quality::tests::enforce_mode_fails_on_unwaived_finding_and_report_mode_does_not 2>&1 | tee target/test-output.log` reports `1 passed`.
- **AC-3** The new self-tests `scans_core_module_src_and_wit_guest_trees` and `scans_xtask_src_tree` each place one unwaived `assert!(true)` in `modules/core-modules/demo/src/lib.rs`, `modules/core-modules/demo/wit-guest/src/lib.rs` (the first test) and `xtask/src/demo.rs` (the second). Each fixture sits beside the clean `crates/demo/tests` file from `minimal_clean_workspace`, and each test asserts `run(ws, false, &[]) == 1`. A third self-test, `does_not_scan_vendor_tree`, asserts exit `0` with the same violation under `vendor/demo/src/lib.rs`. `cargo test -p xtask -- check_test_quality::tests::scans_ check_test_quality::tests::does_not_scan_vendor_tree 2>&1 | tee target/test-output.log` reports `3 passed`.
- **AC-4** The R1 extension flags `assert_eq!(StepLengthUnit::Inch, StepLengthUnit::Inch)` and `assert_eq!(x, x)` as R1. It does not flag `assert_eq!(StepLengthUnit::Inch, StepLengthUnit::Metre)`, `assert_eq!(run_once(), run_once())`, or `assert_eq!(a.x, b.x)`. These are the self-tests `flags_assert_eq_path_self_comparison` and `does_not_flag_assert_eq_calls_or_distinct_paths` (`scan_source` with an `"R1"` rule match). `cargo test -p xtask -- assert_eq_ 2>&1 | tee target/test-output.log` reports `2 passed`.
- **AC-5** `cargo xtask check-test-quality > target/tqr28-gate.log 2>&1` exits `0`, and its last line is `check-test-quality: 0 finding(s) in 0 file(s) [enforce mode]`. `cargo xtask check-test-quality --report modules/core-modules xtask/src` exits `0` with `0 finding(s)`. The second command proves that the widened trees are collected: before this packet, the `xtask/src` filter hit the zero-file guard with exit `1`.
- **AC-6** Each of the 7 xtask sleep lines named in Design notes carries a non-empty `// test-quality:` waiver, on the sleep line or the line before it. Check with `rg -n -B1 'thread::sleep' xtask/src/properties/executor.rs xtask/src/test.rs`: every sleep match has a waiver on the same or the preceding line. The waiver count in the two files rises by exactly 7 over the Step 0 baseline (`rg -c '// test-quality:'`), and `cargo xtask check-test-quality --report xtask/src` exits `0` with `0 finding(s)`.
- **AC-7** `docs/specs/test-quality-remediation-census.json` is the whole-file projection of `cargo metadata`. `diff <(jq -S . docs/specs/test-quality-remediation-census.json) <(cargo metadata --no-deps --format-version 1 | jq -S '[.packages[] | {key: .name, value: ([.targets[] | select(.kind | index("test")) | {target: .name, required: (.["required-features"] // [])}] | sort_by(.target))} | select(.value | length > 0)] | from_entries')` prints nothing. Every `property_*` entry has a non-empty `required` list: `jq '[.[][] | select((.target | startswith("property_")) and (.required | length == 0))] | length'` prints `0`.
- **AC-8** Each census delta between the file committed at #28 start and the regenerated file has one attribution row in `## Closure evidence`, with columns `| target | added/removed/changed | attribution |`. The attribution is the owning packet, or the commit from `git log --diff-filter=A|D`. Count with `N=$(rg -c '^[<>]' target/tqr28-census-delta.txt)`. The rows satisfy `rows_added + rows_removed + 2 × rows_changed == N`, because a feature change prints one `<` and one `>` line and gets a single `changed` row.
- **AC-9** Parity non-weakening, two separately counted tables in `## Closure evidence` (Step 1):
  - `### Parity line verdicts` has exactly `$(wc -l < target/tqr28-parity-unmatched.txt)` data rows.
  - `### Parity fn verdicts` has exactly `$(wc -l < target/tqr28-parity-fns-removed.txt)` data rows.
  - Neither table contains a `| weakened |` cell.
  - `wc -l < target/tqr28-parity-fns-base.txt` is `278`, the authoring-time base count; a different value is a glob regression, investigated before AC-9 counts.
- **AC-10** Docs reflect enforce mode and the widened scope. All five checks succeed:
  - `! rg -q 'ships in \*\*report mode' AGENTS.md`
  - `! rg -q 'Ships in report mode' CONTEXT.md`
  - `rg -q 'xtask/src/\*\*' docs/22_test_quality.md`
  - `! rg -q '^`xtask/src/test.rs`\.$' docs/22_test_quality.md` (the stale constant location that ends the §5 Modes paragraph is gone)
  - `rg -q 'xtask/src/check_test_quality.rs' docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`
- **AC-11** Plan closure: `rg -n '^\*\*Status:\*\* complete' docs/specs/test-quality-remediation-plan.md` matches; `rg -n '^\| final \(PARITY \+ promotion\) \| done' docs/specs/test-quality-remediation-plan.md` matches; `rg -n '^\| 28 \| final-promotion .*\| (generated|implemented) \|' docs/specs/test-quality-remediation-plan.md` matches.
- **AC-N1** Enforcement blocks. Create the untracked scratch file `crates/slicer-schema/tests/tqr28_scratch.rs` containing `#[test] fn scratch() { assert!(true); }`. `cargo xtask check-test-quality` then exits `1` and prints `crates/slicer-schema/tests/tqr28_scratch.rs:1: R1 assert!(true)`. Delete the file, and the AC-5 command exits `0` again. The scratch file is never committed.
- **AC-N2** The vendor exclusion is real: `cargo xtask check-test-quality --report vendor` exits `1` through the zero-file guard (`scan collected zero files`), not with `0 finding(s)`.

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`: enforce mode, exit `0`, `0 finding(s)` (AC-5)
- `set -o pipefail; cargo test -p xtask 2>&1 | tee target/test-output.log`: every xtask self-test passes. Reconcile the count against the pre-packet roster plus the 6 new tests (AC-2, AC-3, AC-4).
- `cargo xtask build-guests --check`: judge by exit code. `0` is fresh; `1` is stale (run `cargo xtask build-guests` and re-check); `3` is an infrastructure error, which is not clean and is a stop. It must be `0` before the workspace ceremony.
- `cargo xtask sync-agents --check`: exit `0` after the AGENTS.md edit.
- Program-close ceremony, dispatched to a sub-agent that returns only `FACT pass/fail` plus the failing-binary list: `cargo xtask test --summary --workspace`. It runs only after every command above has passed. The sub-agent reconciles its binary count against the regenerated census, excluding the feature-gated targets that `--workspace` does not unify on.
- Property lane, dispatched the same way: `cargo xtask test --summary --properties --tier routine --with-scad`. `--with-scad` adds the 3 `property_testing_scad` targets (`slicer-core` `property_geometry_scad`, `slicer-sdk` `property_scripted` and `property_scripted_contracts`). The lane is the execution evidence for the `property_*` census entries that `--workspace` skips.

## Docs impact

- `AGENTS.md` §Test-quality gate and authoring standard: replace the report-mode sentence with enforce mode since row #28. Commit guidance becomes `cargo xtask check-test-quality` (exit 1 on unwaived findings). Also update the sentence "R1/R3/R6/R8 implemented; R2/R4/R5/R7 review-guided until later waves": there are no later waves. It should read that R2/R4/R5/R7 stay review-guided (docs/22 §5), and that R1 now includes the `assert_eq!` pure-path form. Then run `cargo xtask sync-agents` to regenerate the gitignored `CLAUDE.md` mirror. `! rg -n 'ships in \*\*report mode' AGENTS.md` and `! rg -q 'review-guided until later waves' AGENTS.md`
- `docs/22_test_quality.md` §5: correct the scope sentence (whole-file over `src/`, plus `modules/core-modules/**` and `xtask/src/**`; `vendor/**` and `test-guests` excluded, with the reasons). Update the R1 row (`assert_eq!` pure-path form). Rewrite the Modes paragraph for enforce mode, naming `xtask/src/check_test_quality.rs`. Add the R7 calibration note (predicate over test-built input stays review-guided). `rg -q 'xtask/src/\*\*' docs/22_test_quality.md`
- `docs/22_test_quality.md` §2.3 / §2.4: if `support_plan_has_finite_branch_paths` or the `dag_validation_tdd.rs` literal report was fixed by #25/#26, mark the example historical and keep the pattern prose. `rg -q 'support_plan_has_finite_branch_paths' docs/22_test_quality.md`
- `CONTEXT.md` **Test-quality gate**: "Enforce mode since the remediation program's final wave (ADR-0065)." `rg -q 'Enforce mode since' CONTEXT.md`
- `docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`: append an "Implemented" note. The promotion landed in row #28, and the constant lives in `xtask/src/check_test_quality.rs`, not `xtask/src/test.rs` as the Decision paragraph says. Do not rewrite the Decision. `rg -q 'xtask/src/check_test_quality.rs' docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`

## Open questions

- [FWD] CI does not run the gate. `.github/workflows/ci.yml` runs `check-literals` and `cargo test -p xtask`, but not `check-test-quality`, so enforce mode blocks only through the `cargo xtask test` preflight. Adding a CI step that mirrors the `check-literals` one is a user decision outside this packet's surface. Record it in the final §7 row's gap.
- [FWD] If Step 3 measures xtask findings other than the 7 named lines, or any finding in `modules/core-modules/**`, record it under `## Deviations`. Waive it only if it is a legitimate weak form under docs/22 §3, and otherwise stop. Never narrow the scope to drop it.
- [FWD] If a residual R1 pure-path hit remains after #15–#27, delete the self-equality line. If that empties a `#[test]` fn, retire the fn and name it in `## Closure evidence`. If deleting the line would remove the only witness of a contract, stop and ask.
- [FWD] R8 duplicate reporting for nested statements (Design notes) is a cosmetic follow-up.
- [FWD] Recorded gaps carried into the final §7 row, none fixed here:
  - #20 `test_02_facet_class_enum_has_all_variants`;
  - #17 scaffolding negatives (R7 review-guided);
  - #16 the multi-statement `SKIP` guard;
  - #26's content-conditional skips, `GUESTS` roster and serialized-pool overlap;
  - CI wiring.

## Deviations

- **Done early (2026-12-04).** Step 4 (the R1 `assert_eq!` pure-path extension and its two self-tests) and AC-4 landed with the `test-quality-remediation_18_helpers-schema` follow-up, together with both residual-hit removals. Verify AC-4; do not re-implement it.
