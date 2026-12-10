---
packet: test-quality-remediation_28_final-promotion
status: implemented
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
| #26 [FWD] content-conditional skips, the hand-maintained `GUESTS` roster, the serialized-pool overlap | RESOLVED | Closed by the #26 FWD-closure wave (see #26 `## Deviations`, "FWD closure"); nothing carries into the final §7 row. |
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
  - CI wiring.

## Deviations

- **Done early (2026-12-04).** Step 4 (the R1 `assert_eq!` pure-path extension and its two self-tests) and AC-4 landed with the `test-quality-remediation_18_helpers-schema` follow-up, together with both residual-hit removals. Verify AC-4; do not re-implement it.
- **Roster arithmetic (2026-12-08).** Because Step 4 landed early, the Step 0 roster of 242 xtask tests already contains the two AC-4 self-tests. The post-packet roster is 246 (+4: AC-2's enforce test and AC-3's three scope tests), not the +6 the Verification line implies. AC-2, AC-3 and AC-4 all pass.
- **Out-of-packet repairs required by the ceremony (2026-12-09).** Two pre-existing failures blocked the program-close ceremony. Neither is on this packet's surface (its own footprint is `xtask/`, this packet dir, the census and the plan), and both repairs are test-only; no product, macro or WIT behaviour changed.
  - `modules/core-modules/part-cooling/tests/slicer_module_binding_tdd.rs` still pinned `slicer:finalization-layer-finalization/layer-finalization@1.1.0#run` after `d644331d` moved the WIT package to `1.2.0` (the WIT deps file, the `slicer-schema` constants and docs 02/03 already said `1.2.0`). Repaired in `de6841e9`, two literals.
  - The `H-GCODE-EMIT` oracle in `crates/slicer-gcode/tests/property_gcode.rs` compared a declared retract speed with the emitted `F` verbatim, but the emitter converts mm/s → mm/min after rounding to whole mm/s (`retract_feedrate`, canonical `Extruder::retract_speed` per `Extruder.cpp`, introduced `00309d78` on 2026-12-04 — three weeks after the property was authored). Proptest's counterexample was `Unretract (1.125, 13800, Firmware)` against the declared `(1.125, 230.125, Firmware)`; `230.125.round() * 60 = 13800`, so the oracle was stale, not the emitter. Repaired in `32ae4122` by predicting `speed.round() * 60.0` for both `Retract` and `Unretract`; the comparison stays exact and independent, and nothing was relaxed, skipped or marked exempt.

## Closure evidence

### Step 0 baselines (2026-12-08)

- Rows #15–#27 all carry `status: implemented`; the AC-1 loop prints nothing, and no §7 crate row is `open`.
- Base SHA `e213f3c7` is an ancestor of HEAD (`git merge-base --is-ancestor` exit 0).
- HEAD `c7cead9b753c6e08e054f7afc5daaa63021223a8`; full `git status --short` empty, so the diffed trees are committed.
- Pre-packet xtask roster: `242 tests, 0 benchmarks` (`target/tqr28-xtask-roster-before.log`). The two AC-4 self-tests are already in this roster: Step 4 landed early with packet #18 (Deviations), so the post-flip reconciliation is +4 tests, not +6.
- `// test-quality:` waiver baseline: `xtask/src/properties/executor.rs` 2, `xtask/src/test.rs` 0.
- `cargo xtask build-guests --check` exit 0 (fresh).
- `cargo xtask check-test-quality --report` on HEAD: `0 finding(s) in 0 file(s) [report mode]` (exit 0).

### Step 1 parity non-weakening

Command set from `implementation-plan.md` Step 1. Non-vacuity: `target/tqr28-parity-fns-base.txt` has 278 rows, the authoring-time count. The globs matched 49 parity-family removed lines and 126 token-bearing removed lines; after subtracting the re-added lines (`target/tqr28-parity-added.txt`, 14,223 lines), 143 residual lines and 1 residual fn remain, each carrying one verdict below. Verdict tally: 53 strengthened, 67 moved, 17 retired-with-survivor, 6 non-TQR, 0 weakened.

### Parity line verdicts

`target/tqr28-parity-unmatched.txt` has 143 rows; this table has one row per line.

| removed line | commit | verdict | evidence |
|---|---|---|---|
| `"A's first native plane keeps the first_layer_height credit despite the 0.3 catch-up"` | `e864a1c8` | strengthened | message now "A is absent at 0.3 and its first scheduled plane keeps the first_layer_height credit" (`tests/layer_planning_tdd.rs`) |
| `"B's 0.375 native plane keeps the first-layer credit after its catch-up"` | `e864a1c8` | strengthened | per-object presence rows `objects_at ... "each explicit object is present only on its own planes"` (`property_tests.rs`) |
| `"MVP blocker #1 regression: canonical Benchy-path module \` | `9c6a6bf1` | retired-with-survivor | test retired; survivors `slice_e2e_against_real_core_modules_is_diagnosable`, `canonical_core_module_artifacts_are_real_components` (packet 24 survivor map) |
| `"OrcaSlicer parity (PrintApply.cpp:590-594): support_blocker config_delta MUST \` | `9c6a6bf1` | strengthened | guard now asserts `enforcer_keyed` AND `blocker_keyed` with a `PrintApply.cpp` `Print::apply` message (`threemf_fixture_e2e_tdd.rs`) |
| `"OrcaSlicer parity (PrintApply.cpp:590-594): support_enforcer config_delta MUST \` | `9c6a6bf1` | strengthened | guard now asserts `enforcer_keyed` AND `blocker_keyed` with a `PrintApply.cpp` `Print::apply` message (`threemf_fixture_e2e_tdd.rs`) |
| `"docs/specs/layer-module-preparation-plan.md has no `## Lightning geometry/portability gate outcomes` section"` | `990a83fd` | moved | path repointed to `docs/specs/_OLD/layer-module-preparation-plan.md` (`lightning_oracle_tdd.rs`) |
| `"the first explicit native plane keeps first_layer_height after a catch-up"` | `e864a1c8` | moved | message now "the first explicit native plane is credited first_layer_height" (`witness_observations`) |
| `&& tm.y.is_some_and(\|y\| (y - wipe_y).abs() < 0.01)` | `244131d7` | strengthened | exact `TravelMove { entity_id: 11, x: Some(...), y: Some(...), ..Default::default() }` equality (was 0.01 tolerance) |
| `'{canonical}' has reverted to a placeholder .wasm binary. \` | `9c6a6bf1` | retired-with-survivor | test retired; survivors `slice_e2e_against_real_core_modules_is_diagnosable`, `canonical_core_module_artifacts_are_real_components` (packet 24 survivor map) |
| `(entity.path.speed_factor - 0.5).abs() < 1e-6,` | `20413c35` | retired-with-survivor | twin `modify_entity_by_id_applies` retired; survivor `modify_entity_set_speed_factor_applies` pins the same 0.5/1.0 rows |
| `(entity.path.speed_factor - 1.0).abs() < 1e-6,` | `20413c35` | retired-with-survivor | twin `modify_entity_by_id_applies` retired; survivor `modify_entity_set_speed_factor_applies` pins the same 0.5/1.0 rows |
| `(region.effective_layer_height - expected_height).abs() < 1e-4,` | `e864a1c8` | strengthened | tighter `(next_a.1 - 0.2).abs() < 1e-6` with "credited one step" (was 1e-4) |
| `(resolved - 0.1).abs() < 1e-9,` | `95cf54ea` | moved | parameterized row keeps `(r - 0.1).abs() < 1e-9` with a label (`get_abs_value_percent_resolves_against_positive_base`) |
| `(tm.x.unwrap() - model_start_x).abs() < 0.01,` | `244131d7` | strengthened | exact `TravelMove { entity_id: 11, x: Some(...), y: Some(...), ..Default::default() }` equality (was 0.01 tolerance) |
| `(tm.y.unwrap() - model_start_y).abs() < 0.01,` | `244131d7` | strengthened | exact `TravelMove { entity_id: 11, x: Some(...), y: Some(...), ..Default::default() }` equality (was 0.01 tolerance) |
| `(world_z_max - 0.0).abs() < 1e-5,` | `4f66ed96` | strengthened | `transformed_mesh` precondition `assert_eq!(extent, expected_extent)` with literal `Some((0.0, 1.0))`/`Some((0.0, 2.0))`/`Some((5.0, 6.0))` |
| `(world_z_min - (-1.0)).abs() < 1e-5,` | `4f66ed96` | strengthened | `transformed_mesh` precondition `assert_eq!(extent, expected_extent)` with literal `Some((0.0, 1.0))`/`Some((0.0, 2.0))`/`Some((5.0, 6.0))` |
| `(z - 0.0).abs() < 1e-4,` | `f8197f4c` | moved | same 0.0/1e-4 pin via `assert_close` in `raycast_z_down_start_at_surface_returns_surface_z` and the multi-object test |
| `(z - 10.0).abs() < 1e-4 \|\| (z - 0.0).abs() < 1e-4,` | `f8197f4c` | strengthened | disjunction replaced by two `assert_close` calls pinning bottom 0.0 AND top 10.0 (`raycast_z_down_multi_object_scopes_hit_to_requested_object`) |
| `(z - 10.0).abs() < 1e-4,` | `f8197f4c` | moved | same 10.0/1e-4 pin via `assert_close(top_z, 10.0, ...)` |
| `(z - 2.5).abs() < 0.1,` | `f8197f4c` | retired-with-survivor | no-mesh slope test retired; survivor `raycast_z_down_sloped_surface_interpolates_z` (real mesh, `assert_close`) |
| `(z - quantised).abs() < 1e-5,` | `4f66ed96` | strengthened | exact `assert_rows` `(z, is_sync, catchup_bottom, effective_height)` tuples replace the 1e-5 loop check |
| `.config_view(Arc::new(ConfigView::new()))` | `53a8b3b0` | strengthened | `.config_view(Arc::new(parity_config()))` on both legs (shared nonempty parity config) |
| `.expect("set native slice");` | `46ed6f75` | moved | combined `wasm_arena.set_slice(slice.clone())...; native_arena.set_slice(slice)...` |
| `.expect("set wasm slice");` | `46ed6f75` | moved | combined `wasm_arena.set_slice(slice.clone())...; native_arena.set_slice(slice)...` |
| `.map(\|path\| (path.points.len(), path.role.clone()))` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `.position(\|candidate\| (*candidate - z).abs() < COINCIDENCE as f32);` | `e864a1c8` | moved | `.find(\|row\| (global(row) - z).abs() < COINCIDENCE as f32)` (`property_tests.rs`) |
| `.set_slice(non_empty_slice())` | `46ed6f75` | moved | combined `wasm_arena.set_slice(slice.clone())...; native_arena.set_slice(slice)...` |
| `.sparse_infill` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `// Legacy `hybrid(auto)` spellings (old OrcaSlicer files) are` | `5e96e6ab` | moved | union survivor `support_type_family_table_retains_both_holders_and_selects_family` carries the `hybrid(auto)`/`tree(auto)` migration rows and comment |
| `// Orca's manual variant (enforcer-only mode) carries the same` | `5e96e6ab` | moved | union survivor `support_type_family_table_retains_both_holders_and_selects_family` carries the `hybrid(auto)`/`tree(auto)` migration rows and comment |
| `// Orca's own migration and resolves the tree family. Both family` | `5e96e6ab` | moved | union survivor `support_type_family_table_retains_both_holders_and_selects_family` carries the `hybrid(auto)`/`tree(auto)` migration rows and comment |
| `// OrcaSlicer parity guard, symmetric with AC-Mod-4. The blocker side of the` | `9c6a6bf1` | moved | blocker body merged into the combined guard; doc comment removed with it |
| `// OrcaSlicer parity guard. The bridge_support_enforcers.3mf fixture has only` | `9c6a6bf1` | moved | comment reworded: the fixture now "carries" the enforcer (formatting-only) |
| `// OrcaSlicer's `support_type` spelling `tree(auto)` — the raw value` | `5e96e6ab` | moved | union survivor `support_type_family_table_retains_both_holders_and_selects_family` carries the `hybrid(auto)`/`tree(auto)` migration rows and comment |
| `// Quantise from world_z_min to world_z_max in 0.2 mm steps.` | `4f66ed96` | moved | quantise loop deleted; literal `box_its`/`unit_cube_its` build the box (`transformed_model_world_z_tdd.rs`) |
| `// Sort by qty descending (canonical ColPicEncode behaviour).` | `8479aa22` | non-TQR | production fix `8479aa22` ports `byte8bit_encode` and rewrites the ColPic docs; no test pin removed |
| `// Tier strings must be derived from the canonical prefix.` | `5e96e6ab` | strengthened | literal tier pins for three stages with a non-self-referential comment (was "derive from the canonical prefix") |
| `// `build_live_execution_plan` (the canonical helper that routes every` | `9c6a6bf1` | retired-with-survivor | test retired; survivor `main_production_entry_path_uses_bind_module_config_view` (`config_view_encapsulation_source_tdd.rs`) |
| `// it beside the test binary's deps directory, respecting Cargo's target` | `46ed6f75` | moved | loader doc rewritten around the `xtask()` helper (`guest_fixture_freshness_tdd.rs`) |
| `// migrated by Orca itself to `tree(auto)` at config load; a raw 3MF` | `5e96e6ab` | moved | union survivor `support_type_family_table_retains_both_holders_and_selects_family` carries the `hybrid(auto)`/`tree(auto)` migration rows and comment |
| `// object height by up to half a layer (canonical's 496th base` | `e864a1c8` | moved | comment rebuilt around the `Z_EPS`/`SyncGrid` model (`layer-planner-default/src/lib.rs`) |
| `// palette[0] per the canonical nearest-color-merge approximation.` | `8479aa22` | non-TQR | production fix `8479aa22` ports `byte8bit_encode` and rewrites the ColPic docs; no test pin removed |
| `// the same fixture as AC-Mod-4 â€” kept separate so each kind's parity` | `9c6a6bf1` | moved | blocker body merged into the combined guard; doc comment removed with it |
| `//!   (`base_z_f64 > plan.height + 1e-6`, f64) — a participation rule for` | `e864a1c8` | moved | doc now lists `SyncGrid::next_after`/`contains` and `synced_rows` (`property_tests.rs`) |
| `//!   independent event model: object-local native tops (canonical band-midpoint` | `e864a1c8` | strengthened | doc now names `M-LAYERS-SEQ` and the uniform/verbatim/explicit-schedule + raft prefix |
| `//! # Arachne parity audit round 3 — red TDD tests against `parity/arachne`.` | `9c6a6bf1` | strengthened | header now "# Arachne parity audit round 3 — green parity regression locks." |
| `//! * `merge_different_heights`'s catch-up gap test (`height > 1e-6`, f32);` | `e864a1c8` | moved | doc now lists `SyncGrid::next_after`/`contains` and `synced_rows` (`property_tests.rs`) |
| `//! * `merge_different_heights`'s zero sentinel (`\|last_z\| < 1e-6`).` | `e864a1c8` | moved | doc now lists `SyncGrid::next_after`/`contains` and `synced_rows` (`property_tests.rs`) |
| `//! Acceptance criterion: `cargo test -p slicer-runtime --test world_z_canonical_surface_tdd`` | `edd942e0` | moved | crate path corrected to `-p slicer-model-io` |
| `//! All three tests are EXPECTED TO FAIL until Steps 2/4/5 land the real` | `53a8b3b0` | moved | doc now "All three tests pass since packet 41 landed the `EntityMutation` WIT types ..." |
| `//! Deviation from canonical (AC-6): the canonical `compress_thumbnail_colpic`` | `8479aa22` | non-TQR | production fix `8479aa22` ports `byte8bit_encode` and rewrites the ColPic docs; no test pin removed |
| `//! EXPECTED state for Step 1A.  Steps 2–3 define the types.` | `20413c35` | moved | doc now "The enum-typed `EntityMutation` / `SortKey` / `SyntheticLayerData` API is the current API." |
| `//! Every test in this file fails on purpose on the current tree, panicking` | `9c6a6bf1` | strengthened | header now "All four pass on the current tree; each one pins a named OrcaSlicer behavior" |
| `//! Ports OrcaSlicer's `ColPic.cpp` palette/RLE encoder plus the `ColPic_EncodeStr`` | `8479aa22` | non-TQR | production fix `8479aa22` ports `byte8bit_encode` and rewrites the ColPic docs; no test pin removed |
| `//! The failure message *is* the deliverable. Do not `#[ignore]`, weaken, or` | `9c6a6bf1` | strengthened | header now "Do not `#[ignore]`, weaken, or delete these tests to keep the build green — each one is the regression lock for the OrcaSlicer behavior it names." |
| `//! Three RED parity-gap tests (G12, G15, G20) for the `parity/arachne` branch.` | `9c6a6bf1` | strengthened | header now "Four GREEN parity regression locks covering the three parity gaps audited against `parity/arachne` (G12, G15, G20)" |
| `//! `docs/specs/perf-vs-orca/evidence/t15-criterion-refresh/FINDINGS.md`` | `990a83fd` | moved | path repointed to `docs/specs/_OLD/perf-vs-orca/evidence/t15-criterion-refresh/FINDINGS.md` |
| `//! `merge_same_height` keeps its end test and per-object participation filter in` | `e864a1c8` | moved | doc now describes f64 sync planes + `rounding_probe` (`property_tests.rs`) |
| `//! delete these tests to get a green build — each one is closed by` | `9c6a6bf1` | strengthened | header now "Do not `#[ignore]`, weaken, or delete these tests to keep the build green — each one is the regression lock for the OrcaSlicer behavior it names." |
| `//! implementing the named OrcaSlicer behavior.` | `9c6a6bf1` | strengthened | header now "Do not `#[ignore]`, weaken, or delete these tests to keep the build green — each one is the regression lock for the OrcaSlicer behavior it names." |
| `//! with a message of the form:` | `9c6a6bf1` | moved | kept as "panics with a message of the form:" |
| `///     skip warning on the canonical Benchy-path modules.` | `9c6a6bf1` | moved | doc now names `canonical_core_module_artifacts_are_real_components` and `slice_e2e_against_real_core_modules_is_diagnosable` |
| `///    OrcaSlicer-exported file" regression check.` | `edd942e0` | moved | replaced by a `GAP:` block naming the open real-file multi-layer / SupportBlocker arms |
| `///   loaded from an STL or 3MF (`OrcaSlicer.cpp`).` | `e864a1c8` | moved | `slicer-model-io/src/loader.rs` doc now says a project 3MF keeps its authored Z; an STL or non-project 3MF is dropped onto the bed (`ensure_objects_on_bed`) |
| `///   plate. Canonical's CLI applies this unconditionally to every object` | `e864a1c8` | moved | `slicer-model-io/src/loader.rs` doc now says a project 3MF keeps its authored Z; an STL or non-project 3MF is dropped onto the bed (`ensure_objects_on_bed`) |
| `/// - **`filament_minimal_purge_on_wipe_tower`** (canonical's per-filament` | `2ac1ecf1` | non-TQR | wipe-tower fix `2ac1ecf1` moves the key to `effective_purge_volume` after flush-into |
| `/// 1. SupportEnforcer / SupportBlocker layer PARSING against a real OrcaSlicer-exported` | `edd942e0` | moved | replaced by a `GAP:` block naming the open real-file multi-layer / SupportBlocker arms |
| `/// Every supported stage, in canonical STAGE_ORDER-compatible order` | `478d0a69` | moved | `slicer-schema/src/lib.rs` doc derives the row set from `STAGES` and warns row order is not execution order |
| `/// MVP regression guard for blocker #1: canonical Benchy-path modules` | `9c6a6bf1` | retired-with-survivor | test retired; survivors `slice_e2e_against_real_core_modules_is_diagnosable`, `canonical_core_module_artifacts_are_real_components` (packet 24 survivor map) |
| `/// Mirrors OrcaSlicer's `ModelObject::ensure_on_bed` and` | `e864a1c8` | moved | `pnp-cli/src/main.rs` doc now names `is_project_3mf`, `ensure_objects_on_bed` and the `need_arrange` gap |
| `/// Mirrors the `stage_id` column of [`STAGES`] in canonical order.` | `478d0a69` | moved | `slicer-schema/src/lib.rs` doc derives the row set from `STAGES` and warns row order is not execution order |
| `/// Palette entry mirroring OrcaSlicer's `ADList0` node: a 16-bit color and its` | `8479aa22` | non-TQR | production fix `8479aa22` ports `byte8bit_encode` and rewrites the ColPic docs; no test pin removed |
| `/// Ported verbatim from the original `dispatch_tdd.rs`: load the canonical` | `53a8b3b0` | moved | loader doc now "A missing artifact is a build defect, never a reason to skip the dispatch." |
| `/// Verifies that all 15 canonical stage-package WIT files exist on disk.` | `478d0a69` | strengthened | docs now say "every WIT-backed stage", derived from `STAGES` (was the pinned count 15) |
| `/// Verifies that the host's bindgen! blocks reference all 15 canonical stage` | `478d0a69` | strengthened | docs now say "every WIT-backed stage", derived from `STAGES` (was the pinned count 15) |
| `/// `Model::center_instances_around_point` (`Model.cpp`); canonical's CLI` | `e864a1c8` | moved | `pnp-cli/src/main.rs` doc now names `is_project_3mf`, `ensure_objects_on_bed` and the `need_arrange` gap |
| `/// `docs/specs/perf-vs-orca/evidence/t15-criterion-refresh/FINDINGS.md`` | `990a83fd` | moved | path repointed to `docs/specs/_OLD/perf-vs-orca/evidence/t15-criterion-refresh/FINDINGS.md` |
| `/// applies the former unconditionally on load (`OrcaSlicer.cpp`).` | `e864a1c8` | moved | `pnp-cli/src/main.rs` doc now names `is_project_3mf`, `ensure_objects_on_bed` and the `need_arrange` gap |
| `/// parity claim.` | `e864a1c8` | moved | doc replaced by `sync_catchup_witness` doc (LCM example, sync planes 0.375/1.125) |
| `/// regression). OrcaSlicer computes layer Z in `coordf_t` (= `double`) — see` | `e864a1c8` | moved | f64 model doc (`merge_same_height` band-midpoint) replaces the `coordf_t` paragraph |
| `/// writes a real `.gcode` file. Tolerates empty output (zero layers)` | `9c6a6bf1` | strengthened | now "Fails on an empty output file; it does not require every printable feature" + KEEP-review comment |
| `all_zs.dedup_by(\|a, b\| (*a - *b).abs() < 1e-6);` | `e864a1c8` | strengthened | named production `Z_EPS as f32` replaces the literal 1e-6 |
| `assert!((annotation.slope_angle_deg - 30.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.facet_annotations(), annotations.as_slice())` (45.0 and 30.0 pinned in the structs) |
| `assert!((annotation.slope_angle_deg - 45.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.facet_annotations(), annotations.as_slice())` (45.0 and 30.0 pinned in the structs) |
| `assert!((b_catchups[0].2 - 0.1).abs() < 1e-6);` | `e864a1c8` | strengthened | exact `assert_eq!(rows("obj-B"), vec![...])` + `!region.is_catchup` replaces the 0.1 catch-up tolerance |
| `assert!((b_catchups[1].2 - 0.1).abs() < 1e-6);` | `e864a1c8` | strengthened | exact `assert_eq!(rows("obj-B"), vec![...])` + `!region.is_catchup` replaces the 0.1 catch-up tolerance |
| `assert!((builder.synthetic_layers()[0].0 - 5.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(builder.synthetic_layers(), expected.as_slice())` |
| `assert!((extent.0 - 0.0).abs() < 1e-5);` | `edd942e0` | retired-with-survivor | inline identity test retired; survivors `identity_transform_world_z_equals_vertex_z`, `full_vertex_span_covered_by_world_z_extent` |
| `assert!((extent.1 - 48.0).abs() < 1e-5);` | `edd942e0` | retired-with-survivor | inline identity test retired; survivors `identity_transform_world_z_equals_vertex_z`, `full_vertex_span_covered_by_world_z_extent` |
| `assert!((group.z_max - 10.5).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.surface_groups(), groups.as_slice())` (z_max 10.5/5.0, z_min 0.0/1.0 pinned in the structs) |
| `assert!((group.z_max - 5.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.surface_groups(), groups.as_slice())` (z_max 10.5/5.0, z_min 0.0/1.0 pinned in the structs) |
| `assert!((group.z_min - 0.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.surface_groups(), groups.as_slice())` (z_max 10.5/5.0, z_min 0.0/1.0 pinned in the structs) |
| `assert!((group.z_min - 1.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.surface_groups(), groups.as_slice())` (z_max 10.5/5.0, z_min 0.0/1.0 pinned in the structs) |
| `assert!((proposal.catchup_z_bottom - 0.0).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.layers(), proposals.as_slice())` pins z 0.2/0.4/0.6, catchup 1.5, effective 0.15/0.2 |
| `assert!((proposal.catchup_z_bottom - 1.5).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.layers(), proposals.as_slice())` pins z 0.2/0.4/0.6, catchup 1.5, effective 0.15/0.2 |
| `assert!((proposal.effective_layer_height - 0.15).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.layers(), proposals.as_slice())` pins z 0.2/0.4/0.6, catchup 1.5, effective 0.15/0.2 |
| `assert!((proposal.effective_layer_height - 0.2).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.layers(), proposals.as_slice())` pins z 0.2/0.4/0.6, catchup 1.5, effective 0.15/0.2 |
| `assert!((proposal.z - 0.2).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.layers(), proposals.as_slice())` pins z 0.2/0.4/0.6, catchup 1.5, effective 0.15/0.2 |
| `assert!((proposal.z - 0.4).abs() < 1e-6);` | `32203c93` | strengthened | exact `assert_eq!(output.layers(), proposals.as_slice())` pins z 0.2/0.4/0.6, catchup 1.5, effective 0.15/0.2 |
| `assert!((view.bridge_orientation_deg() - 30.0).abs() < f32::EPSILON);` | `20413c35` | strengthened | exact `assert_eq!(view.internal_bridge_angles_deg(), angles.as_slice())` plus every other field and a pristine-default probe |
| `assert!((z_max - 15.0).abs() < 1e-5);` | `edd942e0` | retired-with-survivor | inline translation test retired; survivors `z_translation_shifts_world_z_extent`, `negative_z_translation_gives_negative_world_z` |
| `assert!((z_max - 40.0).abs() < 1e-5);` | `edd942e0` | moved | moved verbatim to `z_scale_doubles_world_z_extent` (`(z_max - 40.0).abs() < 1e-5`) |
| `assert!((z_max - 7.0).abs() < 1e-5);` | `edd942e0` | retired-with-survivor | inline zero-matrix test retired; survivor `zero_matrix_treated_as_identity_canonical_surface` |
| `assert!((z_min - 0.0).abs() < 1e-5);` | `edd942e0` | moved | same 0.0 pin survives in `z_scale_doubles_world_z_extent` and `identity_transform_world_z_equals_vertex_z` |
| `assert!((z_min - 10.0).abs() < 1e-5);` | `edd942e0` | retired-with-survivor | inline translation test retired; survivors `z_translation_shifts_world_z_extent`, `negative_z_translation_gives_negative_world_z` |
| `assert!(matches!(run_native_only(), LayerStageCommit::Infill(_)));` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `assert_eq!(commit_shape(&wasm), commit_shape(&native));` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `canonical_stage_refs.len(),` | `478d0a69` | moved | derived `for stage in wit_backed_stages()` with `wit_host_rs.contains(&canonical)` replaces the 15-entry literal rosters |
| `classify_declared_key, is_declared_float_or_percent_key, parse_orca_point_string,` | `316a6afe` | moved | rustfmt-only re-wrap; the re-export line gains the later `BeltConfig` items |
| `commit_fixture_region_map(&mut bb, &non_empty_slice(), wasm_module.config_view());` | `46ed6f75` | moved | `commit_fixture_region_map(&mut bb, &slice, wasm_module.config_view())` (same nonempty slice) |
| `delta.abs() < 5.0,` | `244131d7` | strengthened | exact successive E differences within 1e-5 over two inputs; the old `0 < delta < 5` bounds are implied |
| `fn commit_shape(commit: &LayerStageCommit) -> Vec<(usize, Vec<(usize, slicer_ir::ExtrusionRole)>)> {` | `53a8b3b0` | strengthened | helper deleted; fn renamed `native_dispatch_matches_wasm_content` and pins full-commit equality |
| `fn dp_zero_tolerance_is_identity() {` | `478d0a69` | retired-with-survivor | survivor `dp_non_positive_tolerance_is_identity` (`crates/slicer-helpers/src/decimate.rs`) |
| `fn native_dispatch_matches_wasm_structurally() {` | `53a8b3b0` | strengthened | helper deleted; fn renamed `native_dispatch_matches_wasm_content` and pins full-commit equality |
| `fn slice_mvp_no_canonical_placeholder_regression() {` | `9c6a6bf1` | retired-with-survivor | test retired; survivors `slice_e2e_against_real_core_modules_is_diagnosable`, `canonical_core_module_artifacts_are_real_components` (packet 24 survivor map) |
| `for canonical in [` | `9c6a6bf1` | retired-with-survivor | test retired; survivors `slice_e2e_against_real_core_modules_is_diagnosable`, `canonical_core_module_artifacts_are_real_components` (packet 24 survivor map) |
| `for canonical in canonical_stage_refs {` | `478d0a69` | moved | derived `for stage in wit_backed_stages()` with `wit_host_rs.contains(&canonical)` replaces the 15-entry literal rosters |
| `for slug in canonical_packages {` | `478d0a69` | moved | `for stage in wit_backed_stages() { let slug = stage.wit_dir; ... }` |
| `if base_z_f64 > plan.height + 1e-6 {` | `e864a1c8` | moved | SyncGrid rewrite: `if (print_z(row) - z).abs() >= Z_EPS as f32 { continue; }` (`layer-planner-default/src/lib.rs`) |
| `if catchup_height > 1e-6 {` | `e864a1c8` | moved | SyncGrid rewrite: `if (print_z(row) - z).abs() >= Z_EPS as f32 { continue; }` (`layer-planner-default/src/lib.rs`) |
| `let LayerStageCommit::Infill(infill) = commit else {` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `let canonical_packages = [` | `478d0a69` | moved | derived `for stage in wit_backed_stages()` with `wit_host_rs.contains(&canonical)` replaces the 15-entry literal rosters |
| `let canonical_stage_refs = [` | `478d0a69` | moved | derived `for stage in wit_backed_stages()` with `wit_host_rs.contains(&canonical)` replaces the 15-entry literal rosters |
| `let gcode = slice_fixture("resources/painted_seams.3mf", config);` | `53a8b3b0` | moved | shared `fixture_mesh`/`core_modules_dir` helpers replace the inline loader setup (`painted_fixture_parity_tdd.rs`) |
| `let mesh = Arc::new(slicer_model_io::load_model(&model_path).expect("model load"));` | `53a8b3b0` | moved | shared `fixture_mesh`/`core_modules_dir` helpers replace the inline loader setup (`painted_fixture_parity_tdd.rs`) |
| `let model_path = root.join(model);` | `53a8b3b0` | moved | shared `fixture_mesh`/`core_modules_dir` helpers replace the inline loader setup (`painted_fixture_parity_tdd.rs`) |
| `let native_index = object_zs[i].iter().position(\|oz\| (*oz - z).abs() < 1e-6);` | `e864a1c8` | moved | `.find(\|row\| (global(row) - z).abs() < COINCIDENCE as f32)` in the independent model (`property_tests.rs`) |
| `let regressed = stderr.contains(&format!("{canonical}/{canonical}.wasm: companion .wasm"))` | `9c6a6bf1` | retired-with-survivor | test retired; survivors `slice_e2e_against_real_core_modules_is_diagnosable`, `canonical_core_module_artifacts_are_real_components` (packet 24 survivor map) |
| `module_dirs: vec![root.join("modules/core-modules")],` | `53a8b3b0` | moved | shared `fixture_mesh`/`core_modules_dir` helpers replace the inline loader setup (`painted_fixture_parity_tdd.rs`) |
| `native_arena` | `46ed6f75` | moved | combined `wasm_arena.set_slice(slice.clone())...; native_arena.set_slice(slice)...` |
| `orca_type_label(&ExtrusionRole::SupportBaseInterface),` | `244131d7` | retired-with-survivor | `emit::tests` twin deleted; survivor crate-root `base_interface_role_maps_to_support_interface_marker` (`crates/slicer-gcode/src/lib.rs`) |
| `panic!("expected infill commit")` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `region` | `53a8b3b0` | strengthened | full `assert_eq!(wasm, native)` commit equality with pinned nonempty infill region/path (structural tuple helper deleted) |
| `support::workspace_root().join("docs/specs/layer-module-preparation-plan.md"),` | `990a83fd` | moved | path repointed to `docs/specs/_OLD/layer-module-preparation-plan.md` (`lightning_oracle_tdd.rs`) |
| `tm.x.is_some_and(\|x\| (x - wipe_x).abs() < 0.01)` | `244131d7` | strengthened | exact `TravelMove { entity_id: 11, x: Some(...), y: Some(...), ..Default::default() }` equality (was 0.01 tolerance) |
| `wasm_arena` | `46ed6f75` | moved | combined `wasm_arena.set_slice(slice.clone())...; native_arena.set_slice(slice)...` |
| `while z <= world_z_max + 1e-6 {` | `4f66ed96` | moved | quantise loop deleted; literal `box_its`/`unit_cube_its` build the box (`transformed_model_world_z_tdd.rs`) |
| `wit_host_rs.contains(canonical),` | `478d0a69` | moved | derived `for stage in wit_backed_stages()` with `wit_host_rs.contains(&canonical)` replaces the 15-entry literal rosters |
| `x.abs() < 1_000.0 && y.abs() < 1_000.0,` | `58a41760` | moved | same 1000.0 bound via `MAX_PLAUSIBLE_MM = 1000.0` (`support_preview_tdd.rs`) |
| `z_after_first >= -1e-4 && (z_after_first % 0.6).abs() < 0.05` | `e864a1c8` | strengthened | per-layer `(z, is_sync_layer, active_regions)` tuple equality replaces the `% 0.6` guard (`test_multi_object_lcm_sync`) |
| `} else if (last_z[i] - 0.0).abs() < 1e-6 {` | `e864a1c8` | moved | SyncGrid rewrite: `if (print_z(row) - z).abs() >= Z_EPS as f32 { continue; }` (`layer-planner-default/src/lib.rs`) |
| `} else if (last_z[index] - 0.0_f32).abs() < COINCIDENCE as f32 {` | `e864a1c8` | moved | `(global(row) - z).abs() < COINCIDENCE as f32` row match (`property_tests.rs`) |

### Parity fn verdicts

`target/tqr28-parity-fns-removed.txt` has 1 row; `target/tqr28-parity-fns-base.txt` has 278 rows (authoring-time count).

| removed fn | commit | verdict | evidence |
|---|---|---|---|
| `native_dispatch_matches_wasm_structurally` | `53a8b3b0` | strengthened | renamed `native_dispatch_matches_wasm_content`; replaces structural shape equality with full `assert_eq!(wasm, native)` commit equality over a pinned nonempty infill region |

### Step 2 census reconciliation

Before (file at #28 start): **35 members, 368 targets, 63 gated**. After (`cargo metadata` projection): **37 members, 405 targets, 74 gated**. The pre-#28 file already carried the per-crate refreshes written by rows #15–#27, so the remaining delta is the program-level drift: 39 added targets, 2 removed, 0 changed. `N = $(rg -c '^[<>]' target/tqr28-census-delta.txt) = 41`; `rows_added + rows_removed + 2*rows_changed = 39 + 2 + 0 = 41`, satisfying AC-8.


| target | added/removed/changed | attribution |
|---|---|---|
| `arachne-perimeters/min_bead_width_default_tdd` | added | `524ccccf` fix(arachne): default min_bead_width to canonical 85% of the nozzle |
| `arachne-perimeters/min_feature_size_config_tdd` | added | `e8935174` test: cover Arachne min feature size percent |
| `machine-gcode-emit/flush_keys_config_schema_tdd` | added | `a21e70ee` feat(wayfinder): tickets 47/50 -- P40 flush placeholders + P43 manual filament change |
| `machine-gcode-emit/manual_filament_change_config_schema_tdd` | added | `a21e70ee` feat(wayfinder): tickets 47/50 -- P40 flush placeholders + P43 manual filament change |
| `machine-gcode-emit/pressure_advance_config_schema_tdd` | added | `6ab3ee66` feat(wayfinder): ticket 42 -- P35 static pressure advance live on host emitter, four adaptive keys returned to queue |
| `overhang-classifier-default/property_overhang_speed` (property_testing) | added | `b630c7b9` test(proptest-openrscad_16): I/O, G-code and module-kernel properties |
| `seam-placer/seam_placer_ac_n2_regression_tdd` | added | `4badb776` test(proptest-openrscad_15): layer, seam and path-ordering properties |
| `seam-placer/staggered_inner_seams_tdd` | added | `b6df1a6b` feat(seam-placer): support staggered inner seams |
| `slicer-config/automatic_value_expansion_tdd` | added | `d9846cef` config-scope-resolution-04: automatic-value-expansion (TASK-565) |
| `slicer-config/layer_range_scope_tdd` | added | `49859f72` config-scope-resolution-09: layer-range scope (TASK-570 implemented) |
| `slicer-config/registry_assembly_tdd` | added | `063e04eb` feat(config): assemble the four-channel config schema registry (packet 01) |
| `slicer-config/registry_census_tdd` | added | `063e04eb` feat(config): assemble the four-channel config schema registry (packet 01) |
| `slicer-config/resolution_floor_clamp_tdd` | added | `0dfbfe25` perf(perimeters): port OrcaSlicer slicing-time contour simplification (ticket 81) |
| `slicer-config/resolved_config_view_tdd` | added | `2be6f001` config-scope-resolution-06: resolved-config-view (TASK-567 implemented) |
| `slicer-config/resolver_validation_tdd` | added | `06958e77` Fix config resolution, SDK parity, and finalization review findings |
| `slicer-config/scope_eligibility_tdd` | added | `e13647b6` config-scope-resolution-07: scope-eligibility (TASK-568 implemented) |
| `slicer-config/scope_resolution_tdd` | added | `c4d4407d` config-scope-resolution-05: scope-resolution-module (TASK-566 implemented) |
| `slicer-config/typed_scope_ingestion_tdd` | added | `50320467` config-scope-resolution-03: typed-scope-ingestion (TASK-564) |
| `slicer-core/arachne_connect_junctions_tdd` | added | `5a6f6afe` fix(arachne): port canonical connectJunctions and close loops at stitch time |
| `slicer-core/arachne_transition_filter` | added | `0543628e` fix(arachne): port canonical beading propagation and filterTransitionMids |
| `slicer-core/arachne_wall_continuity` | added | `5a6f6afe` fix(arachne): port canonical connectJunctions and close loops at stitch time |
| `slicer-core/offset_edge_decimation_tdd` | added | `9c3125d5` perf(core): port canonical pre-offset edge decimation into polygon_ops (t169) |
| `slicer-core/opening_emptiness_tdd` | added | `b56f429a` perf(classic-perimeters): narrow-island opening-emptiness short-circuit (ticket 19) |
| `slicer-core/perimeter_spatial_tdd` (host-algos,perimeter-spatial-test-support) | added | `52b96334` feat(perimeter): exact per-region spatial queries for Classic/Arachne (packet 254) |
| `slicer-core/polygon_ops_clip_batched_tdd` | added | `3175725b` perf(infill-linker): batch one clip engine + execute per invocation (ticket 65) |
| `slicer-core/property_arachne` (host-algos,property_testing) | added | `9ca912be` wip(proptest-openrscad_10_pbt-arachne): beading property and widening gate |
| `slicer-core/property_arachne_contracts` (host-algos,property_testing) | added | `9ca912be` wip(proptest-openrscad_10_pbt-arachne): beading property and widening gate |
| `slicer-core/property_geometry` (property_testing) | added | `cd3d55ef` test(proptest-openrscad_09): geometry, mesh and scripted properties with independent oracles |
| `slicer-core/property_geometry_controls` (property_testing) | added | `cd3d55ef` test(proptest-openrscad_09): geometry, mesh and scripted properties with independent oracles |
| `slicer-core/property_geometry_scad` (property_testing_scad) | added | `cd3d55ef` test(proptest-openrscad_09): geometry, mesh and scripted properties with independent oracles |
| `slicer-core/property_prepass` (host-algos,property_testing) | added | `ee209189` proptest-openrscad_11_pbt-prepass: independent pre-pass properties |
| `slicer-core/property_prepass_controls` (host-algos,property_testing) | added | `ee209189` proptest-openrscad_11_pbt-prepass: independent pre-pass properties |
| `slicer-core/shell_classification_exact_accel_tdd` (host-algos) | added | `e6634152` perf(shell-classification): exact ShellClassification acceleration (t184) |
| `slicer-scad/scad_adapter_contracts` (openrscad) | added | `62f09fb2` wip(proptest-openrscad_03_scad-adapter): verified adapter, engine pin and docs; AC-6 lane execution and packet closure open |
| `slicer-scad/scad_feature_contract` | added | `62f09fb2` wip(proptest-openrscad_03_scad-adapter): verified adapter, engine pin and docs; AC-6 lane execution and packet closure open |
| `slicer-scad/scad_process_limits` (openrscad) | added | `62f09fb2` wip(proptest-openrscad_03_scad-adapter): verified adapter, engine pin and docs; AC-6 lane execution and packet closure open |
| `support-surface-ironing/support_ironing_config_schema_tdd` | added | `951b7ef1` fix: use canonical support ironing gate |
| `traditional-support/support_line_width_config_schema_tdd` | added | `f2e04727` feat(wayfinder): ticket 36 â€” declare support_line_width on both renderers, align auto to canonical |
| `tree-support/support_line_width_config_schema_tdd` | added | `f2e04727` feat(wayfinder): ticket 36 â€” declare support_line_width on both renderers, align auto to canonical |
| `slicer-core/algo_lightning_tdd` (host-algos) | removed | `ea7f5cb4` packet(layer-module-preparation_08) lightning-migration |
| `slicer-core/arachne_stitch_chain_junctions_t_to_fix` | removed | `5a6f6afe` fix(arachne): port canonical connectJunctions (retired by the fix that replaced it) |

### Steps 3-5: scope, R1 extension, enforce flip

- **Scope.** `collect_enforced_files` now walks every `modules/core-modules/<module>/` tree (skipping any directory named `target`) and `xtask/src`; `vendor/**` and `crates/*/test-guests/**` stay out. The body of `run` moved into `scan_violations` (`None` = zero-file scan); `run`'s observable behaviour is unchanged, including the zero-file guard in report mode.
- **New self-tests.** `scans_core_module_src_and_wit_guest_trees`, `scans_xtask_src_tree`, `does_not_scan_vendor_tree` (count assertions from Step 3, exit-code assertions restored at Step 5) and `enforce_mode_fails_on_unwaived_finding_and_report_mode_does_not` (Step 5). xtask roster: 242 → 246 tests.
- **AC-2** `cargo test -p xtask -- --exact check_test_quality::tests::enforce_mode_fails_on_unwaived_finding_and_report_mode_does_not` → `1 passed`.
- **AC-3** `cargo test -p xtask -- check_test_quality::tests::scans_ check_test_quality::tests::does_not_scan_vendor_tree` → `3 passed`.
- **AC-4** `cargo test -p xtask -- assert_eq_` → `2 passed`; full report `0 finding(s)`. Step 4 landed early with packet #18 (`6ca1130e`), so it was verified, not re-implemented.
- **AC-5** `cargo xtask check-test-quality` exit 0, last line `check-test-quality: 0 finding(s) in 0 file(s) [enforce mode]`. `cargo xtask check-test-quality --report modules/core-modules xtask/src` exit 0 with `0 finding(s)`. The widened `xtask/src` tree is additionally proved by `cargo xtask check-test-quality --report xtask/src` exit 0: before this packet that filter hit the zero-file guard.
- **AC-6** `// test-quality:` counts rose exactly 7 over the Step 0 baseline: `xtask/src/properties/executor.rs` 2 → 6, `xtask/src/test.rs` 0 → 3. Every `thread::sleep` in both files carries a waiver on its own or the preceding line (the two pre-existing 60 s fixture waivers are unchanged). `cargo xtask check-test-quality --report xtask/src` exit 0, `0 finding(s)`.
- **AC-N1** One-line scratch `crates/slicer-schema/tests/tqr28_scratch.rs` (`#[test] fn scratch() { assert!(true); }`): `cargo xtask check-test-quality` exit 1 and printed `crates/slicer-schema/tests/tqr28_scratch.rs:1: R1 assert!(true)`. Deleted (never committed); the gate returned exit 0 with `0 finding(s) [enforce mode]`.
- **AC-N2** `cargo xtask check-test-quality --report vendor` exit 1 through the zero-file guard (`scan collected zero files ... path filters vendor`), not `0 finding(s)`.

### Steps 6-7: docs and ledger

- **AC-10** all five checks pass: `! rg -q 'ships in \*\*report mode' AGENTS.md`; `! rg -q 'Ships in report mode' CONTEXT.md`; `rg -q 'xtask/src/\*\*' docs/22_test_quality.md`; `! rg -q '^`xtask/src/test.rs`\.$' docs/22_test_quality.md`; `rg -q 'xtask/src/check_test_quality.rs' docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`. `cargo xtask sync-agents` regenerated the gitignored `.claude/` mirror and `cargo xtask sync-agents --check` exits 0. `docs/22` §2.3/§2.4 now mark the two repaired examples historical (rows #25/#26) and §5 carries the R7 calibration note.
- **AC-11** the three anchored greps match: `**Status:** complete`, `| final (PARITY + promotion) | done`, and queue row 28 with `implemented`; the old `generated` cell is gone.

- **Step 3 pre-waiver measurement (re-run 2026-12-08).** The seven waiver comments were stripped from scratch copies of `xtask/src/properties/executor.rs` and `xtask/src/test.rs` (restored afterwards; `git diff` empty). `target/debug/xtask.exe check-test-quality --report xtask/src` then reported exactly **10 findings on 7 distinct lines in 2 files, all R8**: `executor.rs` 548 (x3), 584, 1611, 2168 (x2); `test.rs` 1221, 1460, 1469. This matches the Design-notes waiver plan; no module finding appeared, so no `## Deviations` entry is required. Output: `target/tqr28-prewavier-findings.log`.

### Step 8: program-close ceremony and property lane (2026-12-09)

- **Workspace ceremony** `cargo xtask test --summary --workspace` → `VERDICT: PASS`, exit 0, after the two pre-existing repairs under `## Deviations`. Digest: 514 `test result:` lines = 373 test-target binaries + 72 lib-unit-test binaries + 69 doctests; **5,915 passed, 0 failed, 14 ignored**. Log: `target/tqr28-workspace-ceremony.log`.
- **Census reconciliation (exact, both directions).** `target/tqr28-census-pairs.txt` holds the census's 405 `(package, target)` rows. `target/tqr28-runnable-targets.txt` is cargo's own answer for the ceremony's feature set (`cargo test --workspace --features slicer-core/host-algos --no-run --message-format=json`, artifacts with `profile.test` and `kind` containing `test`): 373 rows, and `comm -13` prints nothing, so the census contains every target the ceremony can run — no missing entry. The 373 also matches the ceremony's 373 `Running tests` lines exactly. The 32 census targets that cannot run under that feature set are in `target/tqr28-gated-off.txt`: 25 `property_*`, 4 `scad_*`, and `pnp-cli/integrated_provenance_tdd` (`integrated-classic-perimeters`), `slicer-core/perimeter_spatial_tdd` (`perimeter-spatial-test-support`), `slicer-core/voronoi_panic_regression`. The gated `property_*` rows are the property lane's surface, not a workspace gap.
- **Property lane** `cargo xtask test --summary --properties --tier routine --with-scad` → `VERDICT: PASS`, exit 0; 93 `test result:` lines, 0 failed. Its own census reports `lane=scad targets=55 status=0`, and `--with-scad` therefore reaches the three `property_testing_scad` targets. Logs: `target/tqr28-property-lane.log`, confirmation re-run `target/tqr28-property-lane-rerun.log`.
- **Observed flake, no code change.** One intermediate ceremony run failed `cube_4color_gcode_output_tdd::cube_fuzzy_painted_face_jitter_present_on_painted_face_only` (painted-face proxy 12 vs bare-face 12, below the `> 2x` bar). It then passed three consecutive times — alone (2.7 s), the full `executor` binary in parallel (243/243, 63.6 s) and serially (243/243, 115.5 s) — and the final ceremony passed it again. The test, its bins and its threshold are unchanged; the transient is consistent with full-workspace build/test contention rather than a code defect.

### Post-closure: master merge (2026-12-09)

`origin/master` (`898d845c`: T3 workflows, the organic tree engine from `support-generation-remediation_07`, and the scad CLI from ticket 27) merged into the branch as `4f5ace6d`, after this packet closed. Two conflicts were resolved by union:

- `crates/slicer-scheduler/src/lib.rs`: master's `manifest` re-export list is the branch's plus `build_config_schema_json_with_capabilities` and `ConfigSchemaCapabilities`, both present in `manifest.rs:2054` and `manifest.rs:56`.
- `docs/15_config_keys_reference.md`: kept the branch-side `filament_minimal_purge_on_wipe_tower` row; the key is declared at `wipe-tower.toml:87` and applied at `wipe-tower/src/lib.rs:273`.

The merge adds four test targets, which the plan's "each packet refreshes its own crate keys" rule leaves unowned, so the census was regenerated from `cargo metadata` (AC-7's projection diff is empty; `git diff` shows only these four entries):

| target | added/removed/changed | attribution |
|---|---|---|
| `pnp-cli/scad_cli_subcommands` | added | `795f58e0` feat(scad): xtask --scad, capabilities.scad, scad inspect/eval, and fixtures S1-S5 (ticket 27) |
| `pnp-cli/visual_debug_organic_tree_tdd` | added | `dbaa25f9` feat(tree-support-planner): organic tree engine (support-generation-remediation_07) |
| `tree-support-planner/organic_tree_engine_tdd` | added | `dbaa25f9` feat(tree-support-planner): organic tree engine (support-generation-remediation_07) |
| `tree-support-planner/organic_tree_volumes_tdd` | added | `dbaa25f9` feat(tree-support-planner): organic tree engine (support-generation-remediation_07) |

Merged-tree verification (2026-12-09, after `cargo xtask build-guests` rebuilt 68 guests — the merge left fingerprints stale): `cargo clippy --workspace --all-targets -- -D warnings` clean, `check-literals` 0 violations, enforce-mode `check-test-quality` 0 findings, `cargo test -p xtask` **248/248** (the merge added two xtask tests to the 246 above), `build-guests --check` and `sync-agents --check` exit 0, workspace ceremony `VERDICT: PASS` (518 result lines = 377 test targets + 72 lib + 69 doctests; 5,959 passed, 0 failed, 14 ignored) and property lane `VERDICT: PASS` (93 targets, 0 failed; `lane=scad targets=55`). Module `.wasm` artifacts are untracked, so the rebuild left the tree clean.
