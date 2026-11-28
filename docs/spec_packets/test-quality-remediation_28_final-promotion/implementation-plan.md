# Implementation Plan: final-promotion

Run every command from the workspace root after `set -o pipefail; mkdir -p target`. Every `cargo test` tees to `target/test-output.log`; read results from the log and never re-run to see more output. Steps 1 and 2 are evidence-only. Steps 3–5 are TDD in `xtask`: write the new self-test, watch it fail for the stated reason, then change the code. The flip (Step 5) comes last among the code steps, so the gate is already clean when it starts blocking.

## Step 0: Dependency gate and baselines

- Objective: refuse to start before rows #15–#27 have landed, and record the baselines that later steps diff against.
- Surface: none. Results go into a new `## Closure evidence` section at the end of `packet.spec.md`.
  - For each of `docs/spec_packets/test-quality-remediation_{15..27}_*/packet.spec.md`, check for `^status: implemented$`. If a row's packet was archived, its `docs/spec_packets/_OLD/test-quality-remediation_<NN>_*.md` digest carries the same `status:` front-matter line and is accepted instead. The AC-1 command checks both locations.
  - Check that the §7 ledger has no `| <crate> | open` row for ir, model-io, gcode, helpers, schema, macros, sdk, scheduler, wasm-host, runtime or cli (AC-1 command).
  - Run `git merge-base --is-ancestor e213f3c7 HEAD` (exit 0).
  - Require a clean tree for the diffed paths: `git status --short -- crates modules xtask` must print nothing. Step 1 diffs committed trees (`git diff "$BASE" HEAD`), so uncommitted edits would escape the parity check. At authoring it printed 4 entries, among them `crates/slicer-wasm-host/tests/integration/lightning_oracle_tdd.rs`. If it is not empty, stop and ask the user to commit or stash that work. Never stash it yourself without the user's consent.
  - Record `git rev-parse HEAD` and the full `git status --short` (README gotcha 9).
  - Record the pre-packet roster with `cargo test -p xtask -- --list 2>&1 | tee target/test-output.log` (copy it to `target/tqr28-xtask-roster-before.log`), and the `rg -c '// test-quality:'` counts for `xtask/src/properties/executor.rs` and `xtask/src/test.rs`.
  - Run `cargo xtask build-guests --check` and judge by exit code. On `1`, run `cargo xtask build-guests` and re-check. On `3`, stop.
- Verify: the AC-1 command prints nothing.
- Done when: all dependencies are implemented and the baselines are recorded. Otherwise stop and report which row is missing. Do not author around a missing row.

## Step 1: Parity non-weakening check

- Objective: show mechanically that rows #15–#27 loosened no canonical pin or tolerance (Design notes §Parity non-weakening check).
- Surface: evidence only. Commands:

  ```bash
  BASE=e213f3c7
  PF_GLOBS=('crates/*/tests/**/arachne_*.rs' 'crates/**/*parity*.rs' 'crates/**/*oracle*.rs' 'crates/**/*canonical*.rs' 'modules/core-modules/*/tests/**/*parity*.rs' 'modules/core-modules/*/tests/**/*oracle*.rs')
  PF=(); PFX=(); for g in "${PF_GLOBS[@]}"; do PF+=(":(glob)$g"); PFX+=(":(exclude,glob)$g"); done
  PATHS=(':(glob)crates/*/tests/**' ':(glob)crates/*/src/**' ':(glob)crates/*/benches/**' ':(glob)modules/core-modules/**')
  TOK='canonical|orca|parity|tolerance|epsilon|eps|tol|[0-9]e-[0-9]|abs_diff_eq|approx|assert_relative_eq|ulps|abs\(\) *[<>]'
  # (a) parity-family files: EVERY removed line, no token filter (catches exact pins such as `== 21`)
  git diff -U0 "$BASE" HEAD -- "${PF[@]}" | grep -E '^-[^-]' | sed -E 's/^-[[:space:]]*//' | grep -v '^$' > target/tqr28-parity-rm-family.txt
  # (b) all other test-bearing files: removed lines carrying a tolerance/parity token
  git diff -U0 "$BASE" HEAD -- "${PATHS[@]}" "${PFX[@]}" | grep -E '^-[^-]' | grep -iE "$TOK" | sed -E 's/^-[[:space:]]*//' > target/tqr28-parity-rm-token.txt
  sort -u target/tqr28-parity-rm-family.txt target/tqr28-parity-rm-token.txt > target/tqr28-parity-removed.txt
  git diff -U0 "$BASE" HEAD -- "${PATHS[@]}" | grep -E '^\+[^+]' | sed -E 's/^\+[[:space:]]*//' | sort -u > target/tqr28-parity-added.txt
  comm -23 target/tqr28-parity-removed.txt target/tqr28-parity-added.txt > target/tqr28-parity-unmatched.txt
  git grep -h -A3 '#\[test\]' "$BASE" -- "${PF[@]}" | grep -oE 'fn [a-z0-9_]+' | sort -u > target/tqr28-parity-fns-base.txt
  git grep -h -A3 '#\[test\]' HEAD -- "${PF[@]}" | grep -oE 'fn [a-z0-9_]+' | sort -u > target/tqr28-parity-fns-head.txt
  comm -23 target/tqr28-parity-fns-base.txt target/tqr28-parity-fns-head.txt > target/tqr28-parity-fns-removed.txt
  ```

  Record the verdicts in two separate tables under `## Closure evidence`:
  - `### Parity line verdicts`: one row `| <removed line> | <commit> | <verdict> | <evidence> |` per line of `target/tqr28-parity-unmatched.txt`.
  - `### Parity fn verdicts`: one row `| <fn name> | <commit> | <verdict> | <evidence> |` per line of `target/tqr28-parity-fns-removed.txt`.

  For each row:
  - Find the removing commit with `git log -S'<text>' --format='%h %s' e213f3c7..HEAD`.
  - Record one verdict: `moved`, `strengthened`, `retired-with-survivor` or `non-TQR`. The evidence is the new home, the new value, the survivor named in the owning packet's survivor map, or the commit subject.
  - Formatting-only edits (a line re-wrapped by rustfmt) count as `moved`, and the evidence quotes the re-added form.

  Check that the base globs are non-vacuous. At `e213f3c7`, when this packet was authored, they matched 82 files (32,535 lines) and 278 test fns (`wc -l target/tqr28-parity-fns-base.txt`). `TOK` matched 10,790 base lines across `PATHS` and 1,323 inside the parity files. A different fn or file count means the globs changed meaning; investigate before trusting the diffs.
- Verify: AC-9.
- Done when: every residual has a verdict and none is `weakened`. A weakened pin or loosened tolerance is a stop. Report it to the user with the commit, and never restore or alter it in this packet.

## Step 2: Regenerate and reconcile the whole census

- Objective: replace the whole census file with the `cargo metadata` projection and attribute every delta.
- Surface: `docs/specs/test-quality-remediation-census.json`.
  - Save the pre-change file: `cp docs/specs/test-quality-remediation-census.json target/tqr28-census-before.json`.
  - Regenerate it with the AC-7 `jq -S` projection (sorted keys, 2-space indent) and write it over the file.
  - Delta:

    ```bash
    Q='to_entries[] | .key as $k | .value[] | "\($k) \(.target) \(.required|join(","))"'
    diff <(jq -r "$Q" target/tqr28-census-before.json | sort) <(jq -r "$Q" docs/specs/test-quality-remediation-census.json | sort) > target/tqr28-census-delta.txt
    ```

    `diff` exits `1` when there are deltas; that is expected. The file holds one `<` (removed) or `>` (added) line per target. A feature change shows as one of each.
  - For each delta line, add a `## Closure evidence` census row: target, added/removed/changed, and attribution. Attribution is the owning row #15–#27 when its §7 row or packet names the target. Otherwise it is the commit from `git log --diff-filter=A` (added) or `--diff-filter=D` (removed) on the target's `src_path` or old path. Expected non-TQR deltas include the PR #12 `property_*` / `scad_*` targets, the `slicer-config` and `slicer-scad` members, and the two pre-program slicer-core removals (`algo_lightning_tdd`, `arachne_stitch_chain_junctions_t_to_fix`). Re-derive all of them; do not copy this list.
  - Record the before/after totals (members, targets, gated targets) with `jq` in the evidence section.
- Verify: AC-7 and AC-8.
- Done when: the diff command prints nothing, every delta line has an attribution row, and the `property_*` check prints `0`.

## Step 3: Widen the scan scope and waive the xtask findings

- Objective: scan `modules/core-modules/**` and `xtask/src/**` (Design notes §Scan-scope decision).
- Surface:
  - `xtask/src/check_test_quality.rs` `mod tests`: add `scans_core_module_src_and_wit_guest_trees`, `scans_xtask_src_tree` and `does_not_scan_vendor_tree` (AC-3). Build each from `minimal_clean_workspace` and add one `assert!(true)` file. The first two must fail before the code change: `run` returns `0` because the file is not collected.
    - These tests depend on the enforce flip, because `run(ws, false, ..)` returns `1` only when `TEST_QUALITY_ENFORCED` is `true`. Until Step 5, express them through a findings-count helper. Factor the body of `run` into `fn scan_violations(ws, filters) -> Option<Vec<Violation>>`, where `None` means a zero-file scan. Assert on its length, and keep `run`'s observable behaviour unchanged. After Step 5 the AC-3 exit-code assertions also hold. Keep both kinds of assertion.
  - `xtask/src/check_test_quality.rs` `collect_enforced_files`: for each `modules/core-modules/<module>` entry, call `collect_scope(entry.path())` (recursive) instead of `collect_scope(entry.path().join("tests"))`. Skip any path with a `target` component inside the walk. Add `collect_scope(ws.join("xtask/src"))`. Update the `/// Same scope as check_literals::collect_enforced_files.` doc comment and the module `//!` header, which wrongly names `xtask/src/test.rs` as the constant's home, to state the real scope.
  - Run `cargo xtask check-test-quality --report modules/core-modules xtask/src > target/tqr28-scope.log 2>&1`. Expect exactly the 7 xtask lines named in Design notes (10 report lines) and nothing under `modules/`. A different set is a `## Deviations` entry plus the [FWD] rule in Open questions.
  - `xtask/src/properties/executor.rs` and `xtask/src/test.rs`: add the 7 waivers from the Design notes waiver plan, each with its stated reason.
- Verify: `cargo test -p xtask -- check_test_quality::tests 2>&1 | tee target/test-output.log` passes. `cargo xtask check-test-quality --report modules/core-modules xtask/src` reports `0 finding(s)`.
- Done when: AC-6 holds, and the scope self-tests pass on their count assertions.

## Step 4: R1 `assert_eq!` pure-path self-comparison

- Objective: close the #18 [FWD] gap (Design notes §R1 extension).
- Surface: `xtask/src/check_test_quality.rs`:
  - `mod tests`: first add `flags_assert_eq_path_self_comparison` (`assert_eq!(StepLengthUnit::Inch, StepLengthUnit::Inch)` and `assert_eq!(x, x)` each yield an `"R1"` violation from `scan_source`) and `does_not_flag_assert_eq_calls_or_distinct_paths` (`assert_eq!(StepLengthUnit::Inch, StepLengthUnit::Metre)`, `assert_eq!(run_once(), run_once())` and `assert_eq!(a.x, b.x)` yield none). The first must fail before the change.
  - `TestVisitor::visit_macro`: for `assert_eq` / `debug_assert_eq`, run `mac.parse_body_with(Punctuated::<Expr, Token![,]>::parse_terminated)`. If that succeeds and the first two exprs are `Expr::Path` with no `qself`, all `PathArguments::None`, and equal ident sequences, call `flag_if_unwaived(.., "R1", "self-comparison `<path>` in assert_eq!")`. A parse failure is ignored silently.
  - Run `cargo xtask check-test-quality --report > target/tqr28-r1.log 2>&1`. Expect `0 finding(s)`: #18 and #24 removed the six known hits. A residual pure-path hit follows the Open-questions [FWD] (delete the line; never waive it) and is listed in `## Closure evidence`.
- Verify: AC-4.
- Done when: both tests pass and the full report shows 0 findings.

## Step 5: Flip enforce mode

- Objective: make the gate blocking (ADR-0065).
- Surface: `xtask/src/check_test_quality.rs`:
  - Set `pub(crate) const TEST_QUALITY_ENFORCED: bool = true;`.
  - Add the self-test `enforce_mode_fails_on_unwaived_finding_and_report_mode_does_not` (AC-2). It fails while the constant is `false`, so write it first.
  - Restore the AC-3 exit-code assertions in the Step 3 scope tests.
  - `xtask/src/test.rs` `test_command`: reword the preflight comment ("report mode until ...") to describe enforce mode. The code is unchanged.
  - `xtask/src/main.rs` `USAGE`: replace "Report mode until the remediation program's final wave flips enforce mode (ADR-0065)" with "Enforce mode (exit 1 on unwaived findings; ADR-0065)". Keep the `--report` and `[PATHS...]` lines.
- Verify: `cargo test -p xtask 2>&1 | tee target/test-output.log`. Every test passes, and the roster equals the Step 0 roster plus the 6 new tests. Then AC-5 and AC-N1, and AC-N2.
- Done when: `cargo xtask check-test-quality` prints `[enforce mode]` with `0 finding(s)` and exits `0`, and the AC-N1 scratch file has been deleted.

## Step 6: Docs

- Objective: every doc that describes report mode or the scan scope matches the code.
- Surface (the packet's Docs impact bullets):
  - `AGENTS.md` test-quality paragraph, then run `cargo xtask sync-agents`. `CLAUDE.md` is the gitignored mirror; do not stage it.
  - `docs/22_test_quality.md` §5 (scope sentence, R1 row, Modes paragraph, R7 calibration note), and §2.3/§2.4 only if their example symbols no longer show the pattern on HEAD.
  - The `CONTEXT.md` **Test-quality gate** entry.
  - ADR-0065: append an `## Implemented` note (row #28; constant location `xtask/src/check_test_quality.rs`). Leave the Decision text as written.
- Verify: AC-10, and `cargo xtask sync-agents --check` exit `0`.
- Done when: every Docs-impact grep passes.

## Step 7: Ledger and plan closure

- Objective: record the program as complete.
- Surface: `docs/specs/test-quality-remediation-plan.md` only:
  - Header: `**Status:** complete (all crate waves and the final wave landed; enforce mode on).`
  - §7: replace `| final (PARITY + promotion) | open | — | — | — | — |` with one concise row starting `| final (PARITY + promotion) | done`:
    - **Retired/changed symbols:** `TEST_QUALITY_ENFORCED` → `true`; `collect_enforced_files` scope widened; R1 `assert_eq!` path form; 6 new xtask self-tests; 7 xtask waivers; census regenerated whole.
    - **Surviving/new coverage:** the new self-tests; the parity check result (residual count and verdict tally, re-derived).
    - **Validation:** the `cargo xtask check-test-quality` enforce-mode exit `0`, and the workspace ceremony FACT.
    - **Remaining gap:** the recorded [FWD] gaps from Open questions, the CI wiring among them.
  - Queue row #28: set the `status` cell to `implemented` and the `packet dir` cell to `docs/spec_packets/test-quality-remediation_28_final-promotion/`.
- Verify: AC-11.
- Done when: the three anchored greps match.

## Step 8: Gates and ceremony

- Objective: close the packet.
- Surface: none.
  - Run the packet Verification list in order.
  - Dispatch the two whole-suite commands (`cargo xtask test --summary --workspace`, then `cargo xtask test --summary --properties --tier routine`) to a sub-agent. It returns only `FACT pass/fail`, the failing binaries, and the binary count. Do not absorb the full output.
  - A failure only under `--workspace` is reconciled against the narrow runs (AGENTS.md §Feature-gated test files). It is not dismissed as a unification quirk.
- Verify: the full Verification section.
- Done when: every gate is green, the evidence is recorded, and `status:` stays `draft` until `spec-review` closes it.
