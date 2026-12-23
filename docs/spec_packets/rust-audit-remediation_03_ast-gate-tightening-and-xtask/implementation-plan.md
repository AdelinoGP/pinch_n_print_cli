# Implementation Plan: ast-gate-tightening-and-xtask

Implementation starts only after `rust-audit-remediation_01_ci-gate-fail-closed` closes: the AST-gate steps and their criteria read scan results through packet 01's `scan_source` / `scan_violations` / `run_with` shapes, and `.expect(..)` on a `Result` does not compile against the `Vec<Violation>` the tree carries today. Steps 5, 6 and 7 touch modules packet 01 leaves alone, but the packet still lands as one unit.

Every step is test-first: add the failing inline test, confirm it fails for the stated reason, then make it pass. All tests are inline `#[cfg(test)]` modules (or the existing `#[cfg(test)] mod rustc_driver_tests`), so no aggregator line is needed and the test target is always `--bin xtask`. Steps are ordered so each leaves the tree compiling: step 3 widens the literal scan and step 4 absorbs the fallout it reports, and step 1 removes state before step 2 reuses the same visitor.

## Step 1: Delete the unread per-fn assertion flag from the R3 rule (MR-008)

- Objective: stop `FnContext` from advertising a rule the resolver does not implement, and pin the rule it does.
- Surface:
  - `xtask/src/check_test_quality.rs` `FnContext`: drop the `has_assert` field and rewrite its doc comment to state the rule of packet spec D4 (test-gated fn + fixture-mentioning guard; assertions elsewhere in the fn are not an input). `resolve_fn_context`'s doc already states that rule and is left as written, so the two agree.
  - `xtask/src/check_test_quality.rs` `TestVisitor::visit_stmt`: drop the `expr_is_assert` branch of the `Stmt::Expr` arm.
  - `xtask/src/check_test_quality.rs` `TestVisitor::visit_macro`: drop the `assert*` flag write, keeping both R1 checks and the token scan.
  - `xtask/src/check_test_quality.rs` `TestVisitor::visit_expr_binary`: drop the flag write, keeping the `BinOp::Eq` self-comparison check.
  - `xtask/src/check_test_quality.rs` `TestVisitor::visit_expr_method_call`: delete the override whole — the flag write was its only statement, so the default recursive walk is equivalent.
  - `xtask/src/check_test_quality.rs` `expr_is_assert`: delete; the removed `visit_stmt` branch was its only caller.
- Fallout: none outside the module. `FnContext` is private and has one construction site.
- Verify: `cargo test -p xtask --bin xtask -- r3_fires_regardless_of_whether_the_fn_asserts 2>&1 | tee target/test-output.log | tail -5` plus `cargo test -p xtask --bin xtask -- check_test_quality 2>&1 | tee target/test-output.log | tail -5` for the four existing R3 tests (`flags_silent_fixture_skip`, `flags_logged_fixture_skip_return`, `flags_fixture_skip_continue`, `does_not_flag_loud_or_unrelated_early_exits`).
- Done when: the new two-directional test passes, the four existing R3 tests pass unchanged, and the module compiles with no `has_assert` or `expr_is_assert` reference left.

## Step 2: Detect `let … else` fixture skips in R3 (MR-007)

- Objective: make the silent-skip rule see the diverge block of a `let … else`, using the predicate the `if` arm already applies.
- Surface:
  - `xtask/src/check_test_quality.rs` `TestVisitor::visit_stmt`: add a `Stmt::Local` arm. Extract the diverge block (`local.init.as_ref().and_then(|init| init.diverge.as_ref())`, then `Expr::Block(block) => &block.block`), reuse `silent_exit_arm` unchanged, resolve the fixture mention from the initializer expression's span (`local.init.as_ref().map(|init| init.expr.span())`, falling back to `local.span()`), and push `(line, mentions)` onto `self.fn_stack.last_mut()` with `line = local.span().start().line` — the statement's first line, so a multi-line `let … else` reports where the `let` starts and `has_waiver`'s two-line window stays anchored on a line a waiver above the `let` can reach. Do not add a second resolution path — `resolve_fn_context`, the `is_test` gate and the waiver check stay the only ones.
  - `xtask/src/check_test_quality.rs` `TestVisitor::cond_mentions_fixture`: generalize to take a `Span` so both the `if` call site (`iff.span()`) and the new `let` call site share one window implementation; the word list is unchanged. Put the window's direction in the helper's doc comment — the span's start line and the line after it, never the line before — because every in-tree outcome below is decided by it.
  - `xtask/src/properties/executor.rs::property_child_fixture`: **no edit and no waiver.** Its `let Ok(mode) = std::env::var("XTASK_PROPERTY_CHILD_MODE") else { return; };` starts on the line after the `fn` signature, so the window is the `std::env::var(...)` line plus the `return;` line; `fixture` occurs only on the signature, one line above the window, and neither window line carries any of the six words. The arm visits the guard and correctly leaves it alone (packet spec D3). A `// test-quality:` waiver here would record a rule that never fired (`docs/22_test_quality.md` §3), so none is added — the residual gap goes in §5's calibration paragraph instead (next bullet).
  - `docs/22_test_quality.md` §5: R3's *Implemented* column gains `let … else` diverge blocks applied to `Stmt::Local`, the false-positive-calibration paragraph drops `let … else` from its not-detected list while keeping `return Ok(())` there, and the same paragraph names `xtask/src/properties/executor.rs::property_child_fixture` as a blind spot of the six-word list rather than as a waivered form, per Docs impact.
- Fallout: `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`'s two `let Ok(content) = fs::read_to_string(path) else { continue; };` sites (677 and 721) and `crates/slicer-model-io/tests/property_io.rs::centre_fixtures_on_bed`'s `let Some(..) = fixtures_union(objects) else { return; };` must stay clean — they are the calibrations the reused predicate already handles, and a finding on any of them means the arm re-derived the rule instead of reusing it. Expect zero new findings anywhere: the authoring-time sweep counted 24 silent-exit `let … else` statements in the enforce-mode roots, eight of them in a `#[test]` fn, and only the non-`#[test]` `centre_fixtures_on_bed` guard has a fixture-mentioning window (packet spec D3). A red gate run means the arm is reading the window the wrong way round, not that the tree needs waivers.
- Verify: `cargo test -p xtask --bin xtask -- let_else 2>&1 | tee target/test-output.log | tail -5`, then `cargo test -p xtask --bin xtask -- does_not_flag_loud_or_unrelated_let_else_arms 2>&1 | tee target/test-output.log | tail -5`, then `cargo xtask check-test-quality; echo "exit=$?" 2>&1 | tee target/test-output.log` for exit 0, then `rg -q 'test-quality:.*XTASK_PROPERTY_CHILD_MODE' xtask/src/properties/executor.rs; echo "waiver=$?"` for exit 1.
- Done when: AC-4, AC-6 and AC-N2 pass, and AC-5 holds — `cargo xtask check-test-quality` exits 0 over the whole tree with no new `// test-quality:` waiver and none naming `XTASK_PROPERTY_CHILD_MODE`, so AC-4's synthetic fixture is the only thing proving the arm is live.

## Step 3: Gate `check-literals` on test-gated items, not test-gated modules (MR-004, detection half)

- Objective: let `cfg_test_depth` rise for every item a test build adds, so no `#[cfg(test)]` or `#[cfg(all(test, …))]` body is invisible to the scan.
- Surface:
  - `xtask/src/check_literals.rs` `LiteralVisitor::cfg_test_module`: replace with `fn attrs_are_test_gated(attrs: &[Attribute]) -> bool` plus a recursive `fn meta_is_test_only(meta: &syn::Meta) -> bool` implementing packet spec D2's lattice — `Meta::Path` is `test`; an `all` list is test-only when any nested predicate is; an `any` list only when every one is; `Meta::NameValue` and `cfg_attr` never are. Parse the attribute with `attr.parse_args::<syn::Meta>()` and a failed parse is not test-only (a shape the scanner cannot read must not become a silent exemption).
  - `xtask/src/check_literals.rs` `LiteralVisitor`: add a `visit_item` override and a `visit_impl_item` override, each incrementing `cfg_test_depth` around `syn::visit::visit_item` / `syn::visit::visit_impl_item` when `attrs_are_test_gated` holds on that item, and each gated on `matches!(self.mode, ScanMode::CfgTestOnly)` exactly as the module override is today.
  - `xtask/src/check_literals.rs` `LiteralVisitor::visit_item_mod`: delete. `syn::visit::visit_item` dispatches to it, so keeping both double-counts the depth.
  - `xtask/src/check_literals.rs` imports: add `Attribute`, `Item`, `ImplItem`, `Meta` and `Token` to the `syn` use, and drop `ItemMod` — the module visitor it typed is gone.
- `visit_impl_item` is not optional: an associated function's attribute is an `syn::ImplItemFn`, reached only through `visit_item_impl` → `visit_impl_item`. Dropping it leaves `build_with_index` and `force_counters_to_limit` unscanned and the fix half-done.
- Verify: `cargo test -p xtask --bin xtask -- scan_flags_cfg_test_fn_and_impl_items 2>&1 | tee target/test-output.log | tail -5`, then the two lattice tests, then `cargo test -p xtask --bin xtask -- check_literals 2>&1 | tee target/test-output.log | tail -5` for the eight existing scanner tests.
- Done when: AC-1, AC-2 and AC-N1 pass and the pre-existing `scan_ignores_enum_variants_and_non_test_src` (which already asserts a `#[cfg(test)] mod` is in scope) still passes.

## Step 4: Absorb the literal fallout the widened scan reports (MR-004, tree half)

- Objective: leave the workspace green under the widened scope without weakening the watchlist, the waiver rule or the scan roots.
- Surface: run `cargo xtask check-literals` and fix every reported site. The authoring-time sweep expects these, each documented in packet spec D8:
  - `crates/slicer-ir/src/belt.rs::fixture_config` (`BeltConfig`) — keep exhaustive, add an `// exhaustive:` waiver naming the committed belt fixture whose field list must stay compiler-enforced.
  - `crates/slicer-scheduler/src/execution_plan.rs::build_with_index` (`ExecutionPlan`) — keep exhaustive, waiver naming the test-only constructor that must track `ExecutionPlan`'s fields.
  - `crates/slicer-wasm-host/src/preparation.rs::test_binding` (`FrozenPreparationBinding`) — resolve per `docs/21_data_defaults_and_fixtures.md` §6.
  - `crates/slicer-wasm-host/src/marshal/in_.rs`'s `cfg(all(test, not(target_arch = "wasm32")))` module — one `SupportPlanEntry` and four `RegionLayerProposal` literals; the same module's `SlicedRegion` closure already has a rest and must not be touched.
  - `crates/slicer-sdk/src/host_batch.rs`'s `cfg(all(test, not(target_arch = "wasm32")))` module — two `OffsetRequest` literals.
  - `docs/21_data_defaults_and_fixtures.md` §7.1, per Docs impact.
- Fallout: every edited file sits inside a guest dependency closure (`crates/slicer-ir` is a path dependency of the module crates, and `snapshot_from_paths` hashes raw bytes), so guest fingerprints move. Rebuild, then re-check.
- Verify: `cargo xtask check-literals; echo "exit=$?" 2>&1 | tee target/test-output.log`, `cargo xtask check-literals crates/slicer-ir/src/belt.rs crates/slicer-scheduler/src/execution_plan.rs 2>&1 | tee target/test-output.log`, `cargo build --workspace`, then `cargo xtask build-guests` and `cargo xtask build-guests --check; echo "exit=$?"`.
- Done when: AC-3 holds — the workspace scan and each per-path scan exit 0, no `..` rest was added to a site whose exhaustiveness is the point, and `build-guests --check` exits 0 after the rebuild.

## Step 5: Delete the freshness mtime input (MR-009)

- Objective: remove the computed-but-unread `newest_mtime` from the freshness snapshot so content fingerprints are structurally the only input.
- Surface:
  - `xtask/src/build_guests.rs` `FreshnessSnapshot`: drop the `pub newest_mtime: SystemTime` field.
  - `xtask/src/build_guests.rs` `snapshot_from_paths`: drop the `UNIX_EPOCH` seed and the `newest_mtime.max(mtime)` accumulation.
  - `xtask/src/build_guests.rs` `compute_guest_freshness`: drop the `newest_mtime: guest.newest_mtime.max(closure.newest_mtime)` initializer.
  - `xtask/src/build_guests.rs` `file_mtime`: delete — `snapshot_from_paths` was its last caller.
  - `xtask/src/build_guests.rs` imports: drop `SystemTime` and `UNIX_EPOCH` from the top-level `use std::time::{SystemTime, UNIX_EPOCH};` (neither has a non-test use once `file_mtime` and the seed are gone). The `tests` and `lock_divergence_tests` modules have no `std::time` import of their own — they reach `SystemTime::now()` / `UNIX_EPOCH` for their `TempDir` nonces through `use super::*;` — so each of those two test modules gains `use std::time::{SystemTime, UNIX_EPOCH};` in the same edit, or `cargo check --all-targets` breaks.
- Fallout: `FreshnessSnapshot` and `file_mtime` are declared `pub`, but `xtask` is bin-only and `rg -n 'file_mtime|newest_mtime|FreshnessSnapshot' xtask/` finds no use outside `xtask/src/build_guests.rs`; `fingerprint_metadata_path` and `is_stale` are untouched. `crates/pnp-cli-locator/src/lib.rs::staleness_reason`'s doc comment still describes `is_stale` as having mtime disjuncts and names `newest_mtime`; that drift predates this packet and is out of scope (see packet `## Deviations`).
- Verify: `cargo test -p xtask --bin xtask -- freshness_ignores_mtime_when_input_bytes_are_unchanged 2>&1 | tee target/test-output.log | tail -5`, then `cargo test -p xtask --bin xtask -- build_guests 2>&1 | tee target/test-output.log | tail -5` so the fingerprint and freshness suites stay green.
- Done when: AC-8 passes, `file_mtime` has no reference anywhere in `xtask/`, and the freshness tests that already build a fresh guest (`fingerprint_is_written_only_after_final_verification`, `lock_divergence_is_stale_not_infra_error`) pass unchanged.

## Step 6: Distinguish an absent packet source from an unreadable one (MR-014)

- Objective: stop `compact-specs` from writing a digest that dropped a file it could not read, and then deleting the source directory.
- Surface:
  - `xtask/src/compact_specs.rs` `read_opt`: become `fn read_opt(path: &Path) -> Result<Option<String>, String>` — `ErrorKind::NotFound` maps to `Ok(None)`, every other error to `Err` naming `disp(path)` and the I/O error.
  - `xtask/src/compact_specs.rs` `run`: each of the three reads becomes a `match`. `Ok(Some(text))` is the source, `Ok(None)` is the empty string the digest builder already handles, and `Err` prints `  FAIL {slug}: {error}`, increments `failed`, and `continue`s before `build_digest` and before the `remove_dir_all` further down. The existing SKIP arm keeps its message and its increment.
- Fallout: `read_opt` is called three times, all in `run`. The existing `two_file_digest_preserves_spec_design_and_discards_execution_material` test drives `run` over a valid fixture and needs no edit.
- Verify: `cargo test -p xtask --bin xtask -- read_opt_separates_absent_from_unreadable 2>&1 | tee target/test-output.log | tail -5`, `cargo test -p xtask --bin xtask -- run_refuses_to_digest_a_packet_with_an_unreadable_source 2>&1 | tee target/test-output.log | tail -5`, `cargo test -p xtask --bin xtask -- run_digests_healthy_packets_beside_an_unreadable_one 2>&1 | tee target/test-output.log | tail -5`.
- Done when: AC-9, AC-10 and AC-N3 pass, and a packet with any unreadable source leaves both the digest unwritten and the directory intact.

## Step 7: Make the probe classification monotone (MR-016)

- Objective: stop the last statement of `ArgParser::parse` from discarding the probe classifications the token loop and the LLVM-emission arm already made.
- Surface:
  - `xtask/src/rustc_driver.rs` `ArgParser::parse`: replace `self.is_probe = !self.has_cargo_unit_signature();` with `self.is_probe |= !self.has_cargo_unit_signature();` and move the comment with it, so the block explains a union rather than a last word. Keep the `if self.llvm_probe` block's stdin requirement and its `self.is_probe = true;` — that assignment becomes live, not redundant. `has_cargo_unit_signature` is untouched.
- Fallout: `InvocationInfo.kind` feeds `validate_profile` and `accelerated_core`; the two existing tests `autocfg_llvm_probe_is_accepted_only_with_stdin_source` and `cargo_target_information_probe_accepts_stdin_source_operand` must stay green, and no argument list in the crate may become a probe that was a compilation.
- Verify: `cargo test -p xtask --bin xtask -- llvm_probe_stays_a_probe_when_the_invocation_carries_a_unit_marker 2>&1 | tee target/test-output.log | tail -5`, then `cargo test -p xtask --bin xtask -- probe_classification_does_not_over_classify 2>&1 | tee target/test-output.log | tail -5`, then `cargo test -p xtask --bin xtask -- rustc_driver_tests 2>&1 | tee target/test-output.log | tail -5`.
- Done when: AC-N4 and AC-N5 pass, and every existing `rustc_driver_tests` case keeps its current `InvocationKind` expectation.

## Step 8: Close-out gates

- Objective: prove the packet against the gates it hardens, and record the run.
- Surface: no edits. This step exists because most of the packet's findings are in gates and gate-adjacent commands that have to be trustworthy before they can certify anything, so a green acceptance run is itself the artifact.
- Verify, in this order: `cargo build --workspace`; `cargo check --workspace --all-targets`; `cargo clippy --workspace --all-targets -- -D warnings`; `cargo test -p xtask --bin xtask 2>&1 | tee target/test-output.log`; `cargo xtask check-fmt`; `cargo xtask check-literals`; `cargo xtask check-test-quality`; `cargo xtask build-guests --check; echo "exit=$?"`; `cargo xtask gen-config-docs --check`; `cargo xtask sync-agents --check`.
- Done when: every command above exits 0, `cargo test -p xtask --bin xtask` reports no failures, and any divergence from this plan is appended to `packet.spec.md` as a `## Deviations` section naming the row (`MR-004`, `MR-007`, `MR-008`, `MR-009`, `MR-014`, `MR-016`) it touched.
