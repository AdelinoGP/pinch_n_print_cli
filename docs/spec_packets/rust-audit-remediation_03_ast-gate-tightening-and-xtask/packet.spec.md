---
packet: rust-audit-remediation_03_ast-gate-tightening-and-xtask
status: draft
---

# AST gate tightening and `xtask` hardening

## Goal

Make `check-literals` see every test-gated item instead of only test-gated modules, teach `check-test-quality` to detect `let … else` fixture skips, and close four smaller `xtask` defects: an unread per-fn flag in the R3 rule, a freshness input that is computed but never consulted, a `compact-specs` read path that treats an unreadable file as an empty one and then deletes the source, and a `rustc_driver` probe classification that a later assignment overwrites.

## Why

Four of the six findings are one defect class in the two AST gates: **the scanner's notion of "test code" is narrower than the language's**. A gate that under-scans reports green over exactly the code it never read, which is the same failure shape packet 01 fixes for files it cannot parse.

- `xtask/src/check_literals.rs::LiteralVisitor::cfg_test_module` parses a `#[cfg(…)]` attribute with `attr.parse_args::<syn::Ident>()`, so it recognizes the bare `test` predicate and nothing else. `visit_item_mod` is the only place that consults it, so `cfg_test_depth` only rises inside a `#[cfg(test)] mod`. Measured on this tree, in `crates/*/src/**`: 148 bare `#[cfg(test)]` attributes, 139 of them on a `mod` and nine not — eight items (five free functions, two associated functions and one `impl`) plus one `use` import, so eight items a test build adds stay outside the depth guard. The associated functions are `crates/slicer-scheduler/src/execution_plan.rs::build_with_index` and `crates/slicer-wasm-host/src/preparation_store.rs::force_counters_to_limit`; the free functions include `crates/slicer-ir/src/belt.rs::fixture_config`; and the `impl` is `crates/slicer-ir/src/resolved_config.rs::ResolvedConfig`, whose `legacy_to_config_map` is the oracle the item carries. A further nine `mod` declarations are gated by `#[cfg(all(test, …))]`, a form the ident parse rejects outright. `crates/slicer-wasm-host/src/marshal/in_.rs` and `crates/slicer-sdk/src/host_batch.rs` both keep sizeable `cfg(all(test, not(target_arch = "wasm32")))` modules that have therefore never been scanned.
- `xtask/src/check_test_quality.rs::TestVisitor::visit_stmt` matches `Stmt::Expr(Expr::If(..), None)` only, so the `silent_exit_arm` predicate it applies to an `if` arm never reaches a `let … else` diverge block. `let Some(fixture) = … else { return; }` is the same silent skip in a newer brace: the test reports green with zero coverage whenever the fixture lookup falls through. `docs/22_test_quality.md` §5 records the gap as `let … else` "not detected and stays review-guided" — an accurate description of the code and the one recorded decision this packet amends.
- `xtask/src/check_test_quality.rs::FnContext` carries `has_assert`, written from four visitor methods and read by none. `resolve_fn_context` decides on `is_test` and the fixture mention alone, while the field's own doc comment promises the opposite rule ("only a *silent skip* when the fn it belongs to reaches no assertion afterwards"). The promise is also the wrong rule — the canonical false green `flags_silent_fixture_skip` asserts *after* the guard — so the field can neither be kept as documentation nor promoted as a gate. It is dead state that reads as intent.
- Two non-AST `xtask` findings are the same class one level down: a value computed and never used, and a value computed and immediately overwritten. `xtask/src/build_guests.rs::FreshnessSnapshot::newest_mtime` is filled by `snapshot_from_paths` and combined by `compute_guest_freshness`, and no freshness decision reads it — `stale_reason_with_mode` compares content fingerprints and embedded-vs-canonical drift only. `xtask/src/rustc_driver.rs::ArgParser::parse` sets `self.is_probe = true` inside its LLVM-emission arm and then assigns `self.is_probe = !self.has_cargo_unit_signature()` unconditionally two statements later, so an `--emit=llvm-ir` stdin probe that also carries `--error-format=json` is classified `InvocationKind::Compilation`.
- `xtask/src/compact_specs.rs::read_opt` is `fs::read_to_string(path).unwrap_or_default()`, so "absent", "not UTF-8" and "permission denied" are one value. `run` digests the readable siblings, writes a digest missing the unreadable file's design content, and then calls `remove_dir_all` on the source directory. The packets are git-tracked, so nothing is lost from history, but the run reports success for a digest that silently dropped a file it never read.

These belong together because they all live in `xtask/`, none touches production slicing behavior, `G-code` parity risk is `false` on all six census rows, and four of the six are provable by a synthetic-source unit test inside the module they fix. They touch five different `xtask` modules, which is the widest single-crate slice that still leaves the tree compiling after every step.

## Scope

- In: `xtask/src/check_literals.rs` test-scope detection (`cfg_test_depth` gating for `Item` and `ImplItem`, the `#[cfg]` predicate lattice, `visit_item_mod` consolidation).
- In: `xtask/src/check_test_quality.rs` — `let … else` detection on `Stmt::Local`, the `FnContext` field removal, and the R3 rule statement.
- In: `xtask/src/build_guests.rs` — removal of the vestigial mtime input from the freshness snapshot.
- In: `xtask/src/compact_specs.rs` — `read_opt` distinguishing absent from unreadable, and `run`'s failure arm for an unreadable source.
- In: `xtask/src/rustc_driver.rs` — the single probe classification in `ArgParser::parse`.
- In: the tree fallout the widened `check-literals` scan reaches — the newly-scanned literal sites in `crates/slicer-ir/src/belt.rs`, `crates/slicer-scheduler/src/execution_plan.rs`, `crates/slicer-wasm-host/src/{preparation.rs,marshal/in_.rs}` and `crates/slicer-sdk/src/host_batch.rs`.
- In: `docs/21_data_defaults_and_fixtures.md` §7.1 and `docs/22_test_quality.md` §5.
- In: the guest artefacts whose fingerprints move because the fallout edits touch files inside a guest dependency closure (rebuild only; no guest source changes).
- Out: `MR-002`, `MR-003`, `MR-005`, `MR-006`, `MR-013`, `MR-015`, `MR-017` — packet 01, already assigned. This packet builds on packet 01's `scan_source` / `scan_violations` / `run_with` shapes and adds no refusal that packet 01 owns.
- Out: R2, R4, R5 and R7 of `docs/22_test_quality.md` — still review-guided and unassigned; and `return Ok(())` skips, which stay review-guided (this packet detects the `let … else` diverge block only).
- Out: `xtask/src/properties/executor.rs::property_child_fixture` and every other in-tree silent-exit `let … else` — the new arm reports zero new findings on this tree (D3), so this packet adds no `// test-quality:` waiver for it. That env-gated dispatch skip stays outside R3's reach because its guard condition names an environment variable, not a fixture lookup; the residual gap is recorded in `docs/22_test_quality.md` §5 (Docs impact) rather than papered over with a waiver for a rule that never fired (`docs/22_test_quality.md` §3).
- Out: `collect_enforced_files`' roots for either gate, and the out-of-line `#[cfg(test)] mod` follow-through `docs/21_data_defaults_and_fixtures.md` §7.1 records as a blind spot. Widening into `modules/core-modules/*/src/**` or following `mod foo;` into a separate file is a separate decision with its own fallout.
- Out: the host-side freshness contract test (`crates/slicer-runtime/tests/common/integrated_parity_harness.rs::assert_guest_freshness`), which applies its own mtime rule independently of `xtask` (`docs/23_controlled_perimeter_builds.md` §In-tree vs fingerprint staleness).

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (`draft`): this packet consumes `check_literals::scan_source(file_label, src, mode, watch) -> Result<Vec<Violation>, String>`, `check_literals::run_with(ws, report, path_filters, out: &mut dyn std::io::Write) -> i32` with `run` keeping its three-argument signature, `check_test_quality::scan_source(file_label, src) -> Result<Vec<Violation>, String>`, `check_test_quality::scan_violations(ws, path_filters) -> Result<Vec<Violation>, ScanFailure>` with `#[derive(Debug, PartialEq, Eq)] enum ScanFailure { NoFiles, Unparseable(Vec<String>) }`, and `check_test_quality::run_with(ws, report, path_filters, out: &mut dyn std::io::Write) -> i32`. Implementation must wait for packet 01 to close: every acceptance criterion below that reads a scan result calls `.expect("fixture parses")` on that `Result`, which does not compile against the `Vec<Violation>` the tree carries today.

## Design notes

### D1. Test scope is a property of an item's gates, not of `mod`

Replace `LiteralVisitor::cfg_test_module(&ItemMod)` with one predicate over attributes and apply it wherever an item boundary exists:

```rust
/// True when the item exists only in a test build: some `#[cfg]` attribute
/// carries a predicate that cannot hold unless `test` is set.
fn attrs_are_test_gated(attrs: &[Attribute]) -> bool
```

Two visitor overrides consult it — `visit_item` and `visit_impl_item` — each incrementing `cfg_test_depth` around the recursive call and decrementing after, exactly as `visit_item_mod` does today. `visit_item_mod` is then **deleted**: `syn::visit::visit_item` dispatches to `visit_item_mod`, so keeping both double-counts the depth and leaves two implementations of one rule.

The `visit_impl_item` override is not optional. An associated function's `#[cfg(test)]` attribute lives on an `syn::ImplItemFn`, which `visit_item` never sees — `syn::visit::visit_item_impl` walks its members through `visit_impl_item`. Without it, two of those eight items this packet is meant to reach (`crates/slicer-scheduler/src/execution_plan.rs::build_with_index`, `crates/slicer-wasm-host/src/preparation_store.rs::force_counters_to_limit`) stay invisible, and a later reader would reasonably conclude the scope fix works.

### D2. The `#[cfg]` predicate lattice, decided once

`cfg` attributes are conjunctive: an item with `#[cfg(test)] #[cfg(feature = "x")]` exists only when both hold. So a single test-carrying predicate makes the whole item test-only, and `attrs.iter().any(..)` is the correct outer quantifier (it is what the current code does, and it stays).

Inside one predicate the quantifiers invert, and getting that backwards would silently exempt real test code or scan production code:

| Predicate | Test-only? | Why |
|---|---|---|
| `test` | yes | the item exists only under `--test` |
| `all(test, …)` | yes | `all` requires every conjunct; `test` is one of them |
| `all(…, test, …)` | yes | same row, any position |
| `any(test, …)` | **no** | true when `test` is off and the other disjunct holds — `docs/21_data_defaults_and_fixtures.md` §7, item 4 records this exemption deliberately |
| `not(test)` | **no** | the opposite gate |
| `cfg_attr(test, …)` | **no** | an attribute, not a gate |

Parse with `attr.parse_args::<syn::Meta>()`, then match: `Meta::Path` is `test`; `Meta::List` whose path is `all` is test-only when **any** nested predicate is (`list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)`); `Meta::List` whose path is `any` is test-only only when **every** nested predicate is, which no realistic site satisfies and is therefore the safe direction; everything else is not test-only. `Meta::NameValue` (`feature = "test"`) is never test-only.

`ScanMode` does not change. `ScanMode::CfgTestOnly` still means "scan only what a test build adds", and `ScanMode::WholeFile` still ignores `cfg_test_depth` (the visitor's `in_scope()` is unchanged), so crate `tests/**` and `benches/**` keep scanning whole files.

### D3. R3 for `let … else`: one predicate, two statement shapes

Extract nothing new. `silent_exit_arm(&syn::Block) -> bool` already answers the question for a block — "does this block end in a bare `return`, or in a `continue` after at least one log statement, with nothing but log statements before it" — and a `let … else` diverge is a block. Add a `Stmt::Local` arm to `TestVisitor::visit_stmt`:

- Require `local.init.as_ref().and_then(|init| init.diverge.as_ref())`.
- Convert the diverge expression to a block: `Expr::Block(block) => Some(&block.block)`, `_ => None`. A `let … else { panic!(…) }` and a `let … else { generate(&path); return; }` both resolve through the existing predicate to "not a silent exit", which is the point — the calibration set carries over unchanged instead of being re-derived.
- Resolve the fixture mention from the `Local`'s own text, not the enclosing `if`'s: reuse `cond_mentions_fixture`'s window logic through a helper that takes a `Span` (the `if` call site passes `iff.span()`, the `let` call site passes the initializer expression's span when `init` is present, falling back to `local.span()`), so a multi-line `let` still finds `read_to_string`/`exists` on the initializer line.
- Push `(line, mentions)` onto `self.fn_stack.last_mut()` exactly as the `if` arm does, so `resolve_fn_context` — and therefore the `#[test]`-only gate and the waiver check — stays the single resolution point for both shapes. `line` is `local.span().start().line`, the statement's own first line, not the initializer's: the `if` arm reports the `if`'s first line, and `has_waiver`'s two-line window is anchored on whatever line it is given, so a multi-line `let … else` whose waiver sits above the `let` stays waivable only if the finding names the `let`.

Calibrations this reuses rather than re-decides. Every in-tree site named below must stay clean; where the tree has no site for a shape, the calibration is synthetic and the criterion says so.

- `continue` with no preceding log is a loop filter, not a skip — `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs`'s `let Ok(content) = fs::read_to_string(path) else { continue; };` inside a directory walk. This one *does* name a fixture-lookup word in its window (`read_to_string`) and stays clean on the `silent_exit_arm` half of the predicate, which is the point of reusing it rather than re-deriving it.
- A loud diverge is not silent: `panic!(..)` in the else block.
- `silent_exit_arm` demands a *bare* `return`, so a valued `return Err(..)` is never a candidate and never reaches the mention test. No in-tree site exercises that shape in a `#[test]` fn, so AC-N2 pins it synthetically instead of citing one.
- The sharpest calibration of the `is_test` gate on this tree: `crates/slicer-model-io/tests/property_io.rs::centre_fixtures_on_bed`'s `let Some((min, max)) = fixtures_union(objects) else { return; };` is a bare-return silent-exit guard whose window names a fixture (`fixtures_union`), and it stays clean only because the fn is a non-`#[test]` helper.

The window is one-sided, and that decides the in-tree outcome. `cond_mentions_fixture` joins `self.lines[start.saturating_sub(1)..=start.min(len - 1)]` — 0-based, so the 1-based lines `L..=L+1` where `L` is the start line of the span it is given. It reads the guard's own line and the line *after* it, never the line before. The generalized helper keeps that shape and its doc comment must say so, because every calibration above depends on it.

Measured against the enforce-mode roots (`crates/*/{src,tests,benches}/**`, `modules/core-modules/*/**`, `xtask/src/**`), this arm adds **zero** in-tree findings. Twenty-four `let … else` statements in that scope have a silent-exit diverge block; eight of them sit inside a `#[test]` fn, and exactly one has a fixture-mentioning window — `crates/slicer-model-io/tests/property_io.rs::centre_fixtures_on_bed`'s guard above, which is not a `#[test]` fn, so the `is_test` gate is the only thing keeping it clean. The remaining sixteen sit outside any `#[test]` fn — thirteen in production `src/` code, three in `tests/` helpers such as `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs::collect_files` — and the `is_test` gate filters all of them. The only one in `xtask/src/**` is `xtask/src/properties/executor.rs::property_child_fixture`:

```rust
fn property_child_fixture() {                                        // line 1561
    let Ok(mode) = std::env::var("XTASK_PROPERTY_CHILD_MODE") else { // line 1562
        return;                                                      // line 1563
    };
```

The `let` starts on the signature's *next* line, so the window is 1562–1563: the `std::env::var(...)` initializer and the `return;`. `XTASK_PROPERTY_CHILD_MODE` is none of the six words, and `fixture` occurs only on line 1561 — the signature — one line above the window's start and outside it. Passing `local.span()` instead of the initializer's span does not change this, because a `Local` starts on the same line as its initializer here. So the site is a silent-exit *shape* the arm visits and correctly leaves alone: the rule is "the condition mentions a fixture lookup", and an env-var read is not one. A reader who expects a finding here is reading the rule as "the enclosing fn is named after a fixture", which it has never been.

No waiver is added, because none is earned: a `// test-quality:` line for a guard the gate never flagged records a rule that did not fire (`docs/22_test_quality.md` §3). What the site is, instead, is a blind spot of the six-word list rather than of the new arm; `docs/22_test_quality.md` §5 names it as such (Docs impact) so the gap is recorded where the rule is documented, not papered over where it is not. AC-4's synthetic fixture is the positive control that the arm is live — a green tree cannot show that on its own.

### D4. `FnContext`: delete the flag, state the rule where it is decided

`has_assert` goes, with the four write sites that feed it (`visit_stmt`'s `expr_is_assert` branch, `visit_macro`'s `assert*` branch, `visit_expr_binary`'s unconditional `true`, `visit_expr_method_call`'s `expect`/`unwrap`/`unwrap_err` branch). `FnContext` keeps `is_test` and `silent_exits`, and its doc comment states the rule the code implements:

> A silent-exit guard is an R3 finding when it sits in a `#[test]` fn and its condition mentions a fixture lookup. The presence or absence of assertions elsewhere in the fn is not an input: the canonical false green this rule catches asserts *after* the guard, so the assertion count and the finding are independent.

`resolve_fn_context`'s doc comment already states that rule correctly — "any silent-exit guard on a fixture-lookup condition inside a `#[test]` fn is a silent skip" — so it is kept as written and `FnContext`'s is rewritten to match it. One rule, one statement, on the type that carries the state.

`visit_expr_binary` keeps its R1 self-comparison check and loses only the flag write.

### D5. Freshness: delete the input the judgement never reads

`FreshnessSnapshot` loses `newest_mtime`; `snapshot_from_paths` loses the `newest_mtime` accumulation and its `UNIX_EPOCH` seed; `compute_guest_freshness` loses the `newest_mtime: guest.newest_mtime.max(closure.newest_mtime)` field. `file_mtime` loses its last caller and goes with them.

Content is already the authority, and it is the right one: a clone or a checkout rewrites every mtime without changing a byte, and `docs/23_controlled_perimeter_builds.md` §In-tree vs fingerprint staleness already states that `build-guests --check` "judges content fingerprints … it never compares mtimes". Before this change that sentence was true because nothing consulted the value; after it, true because there is no value. `metadata_matches` over `fingerprint_metadata_path_for_mode`'s sidecar stays the only freshness input, alongside `drift_reason`.

The guest-side mtime rule in `crates/slicer-runtime/tests/common/integrated_parity_harness.rs::assert_guest_freshness` is a different gate with its own contract and is untouched (`docs/23` §In-tree vs fingerprint staleness explains the apparent contradiction; do not "unify" them).

### D6. `read_opt`: absent, empty and unreadable are three states

```rust
/// One optional packet source file. `Ok(None)` when it does not exist,
/// `Err` with the path and the I/O error when it exists and cannot be read.
fn read_opt(path: &Path) -> Result<Option<String>, String>
```

`ErrorKind::NotFound` maps to `Ok(None)`; every other error maps to `Err`. In `run`, each of the three reads becomes a `match`: `Ok(Some(text))` is the source, `Ok(None)` is the empty string the digest builder already handles, and `Err` prints `FAIL <slug>: <path>: <error>`, increments `failed`, and `continue`s **before** `build_digest` and before the `remove_dir_all` further down. A lossy digest is exactly as unacceptable as the deletion: write neither.

The existing SKIP arm keeps its message and its `failed` increment; it now means what it says (all three files absent) rather than also covering "present but unreadable". `run`'s return stays `i32::from(failed > 0)`, so a per-packet read failure is exit 1, distinct from the exit 2 that a fatal `docs/spec_packets/_OLD` read already returns.

A test creates the unreadable state portably without permissions or a `filetime` dependency: `fs::write(path, [0xFF, 0xFE])` is a file that exists and is not UTF-8, so `read_to_string` returns `InvalidData` on both hosts. A directory at the same path is the alternative.

### D7. `ArgParser::parse`: one classification, computed once

Three statements currently decide `is_probe`: the four direct sets inside the token loop (`-vV`/`-V`/`--version`, `--explain`, both `--print` forms), the in-arm `self.is_probe = true` under `if self.llvm_probe`, and the unconditional `self.is_probe = !self.has_cargo_unit_signature()` that ends the function. The last statement discards the first two groups whenever the invocation carries any Cargo unit marker.

Make the classification monotone instead of sequential:

```rust
self.is_probe |= !self.has_cargo_unit_signature();
```

Nothing else moves. The LLVM-emission arm keeps its `Err` unless the source operand is stdin, so by the time that line runs `llvm_probe` implies stdin; the direct sets in the loop can only add. An `--emit=llvm-ir` stdin probe carrying `--error-format=json` is then a probe (it is one: it emits no executable, which is the whole reason `validate_emit` classifies it), while an ordinary unit compilation carrying `--error-format=json` and no probe flag stays `InvocationKind::Compilation`, which is what `validate_profile`'s accelerated arms key on.

### D8. The literal sites the widened scan reaches

Authoring-time measurement only; the gate's own output is authoritative and the implementer re-runs it. Every site below is an exhaustive literal of a `pub`, ≥5-named-field struct defined under `crates/*/src/**` — the watchlist rule of `docs/21_data_defaults_and_fixtures.md` §3 — inside an item the scan did not previously enter:

- `crates/slicer-ir/src/belt.rs::fixture_config` — `BeltConfig`, seventeen fields, all spelled.
- `crates/slicer-scheduler/src/execution_plan.rs::build_with_index` — `ExecutionPlan`, eight fields, all spelled.
- `crates/slicer-wasm-host/src/preparation.rs::test_binding` — `FrozenPreparationBinding`, eight fields, all spelled.
- `crates/slicer-wasm-host/src/marshal/in_.rs`'s `cfg(all(test, not(target_arch = "wasm32")))` module — one exhaustive `SupportPlanEntry` and four exhaustive `RegionLayerProposal` literals. The module's `SlicedRegion` closure already ends in `..Default::default()` and must stay unflagged: it is the fixture that proves the scan keys on the missing rest, not on the type name.
- `crates/slicer-sdk/src/host_batch.rs`'s `cfg(all(test, not(target_arch = "wasm32")))` module — two exhaustive `OffsetRequest` literals, five fields each.

Two of these must stay exhaustive and take an `// exhaustive: <reason>` waiver, because the whole point of the site is that a new field forces an edit: `build_with_index` is a test-only constructor that must track `ExecutionPlan`'s field list, and `fixture_config` is the committed belt fixture whose shape a field addition is supposed to break. The rest convert to a `..` rest only when the type's `Default` reproduces every field the literal spelled (`docs/21_data_defaults_and_fixtures.md` §6 — omit default-equal fields, never spell-all-plus-rest) and the constructed value stays equal field for field; a conversion that would change what the test builds is a silent weakening of the assertion, so that site takes the waiver instead. Where `Default` does not exist, the waiver is the answer, not a fabricated empty base.

Editing files under `crates/slicer-ir/src`, `crates/slicer-sdk/src`, … changes the *bytes* of inputs inside guest dependency closures — `snapshot_from_paths` hashes raw file contents, not compiled output — so `cargo xtask build-guests --check` reports stale until the guests are rebuilt. That is a fingerprint consequence of a test-only edit, not a regression; rebuild and re-check to exit 0.

### D9. Test-discipline notes

- All new tests are inline `#[cfg(test)]` modules in the module they cover. `xtask/tests/` does not exist, `xtask` is binary-only, and the test target for every criterion is `--bin xtask`; `docs/spec_packets/README.md` gotcha 4 does not apply.
- `xtask/src/**` is inside `check-test-quality`'s enforce-mode scan and outside `check-literals`' scan roots. New `xtask` test code therefore needs `// test-quality:` waivers if it trips a rule, never `// exhaustive:` ones.
- No in-process stdio capture. Assertions read a `&mut dyn std::io::Write` sink (packet 01's `run_with`) or a returned value; `env!("CARGO_BIN_EXE_xtask")` does not exist for a `#[cfg(test)]` module compiled into the binary.
- Fixtures reuse each module's existing temporary-directory helper: `TempDir` in `xtask/src/check_literals.rs`, `xtask/src/check_test_quality.rs` and `xtask/src/build_guests.rs`, `test_root`/`remove_test_root` in `xtask/src/rustc_driver_tests.rs`, and the inline workspace path `two_file_digest_preserves_spec_design_and_discards_execution_material` already builds in `xtask/src/compact_specs.rs` (`compact_specs.rs` has no `TempDir`). Nothing may add an `exists()`-gated early return: `xtask/src/**` is scan-scoped for R3 itself, and a new silent skip in a test would be flagged by the gate it is testing.
- `fresh_ctx`, `wit_artifact` and `GuestSpec` in `xtask/src/build_guests.rs`'s test module already build a fresh guest with a fingerprint sidecar and a decodable artifact; the freshness criterion builds on them instead of a new fixture harness.

## Acceptance criteria

- **AC-1** `#[cfg(test)]` on a free fn and on an impl makes its body test scope. `scan_source("fixture.rs", src, ScanMode::CfgTestOnly, &watched()).expect("fixture parses")` over a fixture holding `#[cfg(test)] fn helper() -> Watched { Watched { a: 1, b: 2 } }`, `#[cfg(test)] impl Watched { fn make() -> Self { Self { a: 1, b: 2 } } }` and a third, un-gated `fn production() -> Watched { … }` returns exactly two violations, whose `line`s are the two gated literals' opening lines and whose `type_name` is `Watched` for both. Red on the current tree, which returns zero. `cargo test -p xtask --bin xtask -- scan_flags_cfg_test_fn_and_impl_items 2>&1 | tee target/test-output.log | tail -5`
- **AC-2** `#[cfg(all(test, …))]` is test scope and `#[cfg(any(test, …))]` is not. `scan_source` in `ScanMode::CfgTestOnly` over a fixture holding `#[cfg(all(test, feature = "host-algos"))] mod t { fn f() -> Watched { Watched { a: 1, b: 2 } } }`, `#[cfg(any(test, feature = "test"))] mod p { fn f() -> Watched { … } }` and `#[cfg(all(not(target_arch = "wasm32"), not(test)))] fn q() -> Watched { … }` returns exactly one violation, at the `all(test, …)` module's literal. The `any` and `not(test)` halves are the negatives the lattice of D2 exists to protect. `cargo test -p xtask --bin xtask -- scan_treats_cfg_all_test_as_test_scope_and_any_or_not_test_as_production 2>&1 | tee target/test-output.log | tail -5`
- **AC-N1** An un-gated item stays production and stays exempt. `scan_source` in `ScanMode::CfgTestOnly` over a fixture holding only `pub fn make() -> Watched { Watched { a: 1, b: 2 } }`, `impl Watched { pub fn build() -> Self { Self { a: 1, b: 2 } } }` and `fn bare() -> Watched { Watched { a: 1, b: 2 } }` returns an empty vector, and `scan_source` in `ScanMode::WholeFile` over the same source returns three violations — so the depth guard is what exempts them and the scan mode is what selects, not an accidental match failure. `cargo test -p xtask --bin xtask -- scan_ignores_ungated_production_items 2>&1 | tee target/test-output.log | tail -5`
- **AC-3** The workspace is clean under the widened scope, with the two sites that must stay exhaustive saying so. `cargo xtask check-literals` exits 0 over the whole workspace, and each of `crates/slicer-ir/src/belt.rs::fixture_config` (`BeltConfig`) and `crates/slicer-scheduler/src/execution_plan.rs::build_with_index` (`ExecutionPlan`) carries either a `..` rest or a `// exhaustive:` waiver whose reason is non-empty; `cargo xtask check-literals crates/slicer-ir/src/belt.rs crates/slicer-scheduler/src/execution_plan.rs` exits 0 on its own. Each remaining site of D8 resolves the same way, and `cargo xtask check-literals crates/slicer-wasm-host crates/slicer-sdk` exits 0 — including the `SlicedRegion` closure in `crates/slicer-wasm-host/src/marshal/in_.rs`'s test module, which stays unflagged because its rest is present. `cargo xtask check-literals; echo "exit=$?" 2>&1 | tee target/test-output.log`
- **AC-4** A `let … else` fixture skip is an R3 finding. `r3_lines` over a fixture holding `#[test] fn t() { let Some(fixture) = load_fixture() else { eprintln!("SKIP: no fixture"); return; }; assert_eq!(run(&fixture), 1); }` returns exactly the `let` statement's line, and the same fixture with `else { continue; }` after a preceding `eprintln!` inside a `for` loop inside a `#[test]` fn returns that `let`'s line. Red on the current tree, which returns an empty vector for both. `cargo test -p xtask --bin xtask -- flags_silent_fixture_skip_in_let_else 2>&1 | tee target/test-output.log | tail -5`
- **AC-N2** The `if`-arm calibrations carry over to `let … else` unchanged. `r3_lines` returns an empty vector for a fixture holding each of: `let Some(x) = load() else { panic!("fixture missing") }` (`panic!` is loud); `let Ok(p) = read(p) else { generate(&p); return; }` (the arm does work); `let Some(x) = load() else { continue; };` with no preceding log statement (a loop filter); `let Some(x) = load() else { return Err(missing) }` (a valued return); and the AC-4 `return;` form inside a plain `fn helper()`, not a `#[test]`. `cargo test -p xtask --bin xtask -- does_not_flag_loud_or_unrelated_let_else_arms 2>&1 | tee target/test-output.log | tail -5`
- **AC-5** The widened R3 scan keeps the tree green and needs no new waiver. `cargo xtask check-test-quality` exits 0 in enforce mode over the whole tree with zero new `// test-quality:` waivers: `rg -q 'test-quality:.*XTASK_PROPERTY_CHILD_MODE' xtask/src/properties/executor.rs` finds nothing (exit 1), and `rg -c 'test-quality:' xtask/src/properties/executor.rs` still prints the file's pre-packet count (6 on this tree). `xtask/src/properties/executor.rs::property_child_fixture` is the arm's only input in `xtask/src/**` and it does not fire — its window is the `let` line plus the `return;` line, and `fixture` sits one line higher, on the signature (D3) — so a waiver there would be a record of a rule that never fired (`docs/22_test_quality.md` §3). AC-4's synthetic fixture is the positive control that the arm is live; this criterion covers the real tree and never replaces it, because a gate that reports nothing and a gate that is not wired both exit 0. If a later scan reports an in-tree site this authoring-time sweep missed, resolve it the way AC-4's fixture is shaped — a silent-exit `let … else` whose window names a fixture lookup inside a `#[test]` fn is a finding, and it either takes a `// test-quality:` waiver naming the gate or its guard is fixed — and record the divergence under `## Deviations` naming MR-007. `cargo xtask check-test-quality; echo "exit=$?"; rg -q 'test-quality:.*XTASK_PROPERTY_CHILD_MODE' xtask/src/properties/executor.rs; echo "waiver=$?" 2>&1 | tee target/test-output.log`
- **AC-6** The `let … else` finding sits under the same two-line waiver rule as the `if` arm. `r3_lines` over a fixture holding `let Some(fixture) = load_fixture() else { return; };` preceded by `// test-quality: intentional env-gated skip — FIXTURE_ROOT dispatch` returns an empty vector, while the same guard with the waiver on the enclosing `#[test] fn`'s attribute line — two or more lines above the `let` — still returns that `let`'s line. `cargo test -p xtask --bin xtask -- let_else_finding_honours_the_two_line_waiver 2>&1 | tee target/test-output.log | tail -5`
- **AC-7** R3 is decided without consulting the enclosing fn's assertions. Two fixtures that differ only in what follows the guard both produce exactly one R3 at the guard's line: one where the `#[test]` fn continues into `assert_eq!(run(&fixture), 1)`, and one where it continues into a bare `println!` with no assertion at all. No value of a per-fn assertion flag can satisfy both, so the deleted `has_assert` cannot return as an input in either direction. `cargo test -p xtask --bin xtask -- r3_fires_regardless_of_whether_the_fn_asserts 2>&1 | tee target/test-output.log | tail -5`
- **AC-8** Freshness is content-only, and cannot consult a clock. Rewriting one of a fresh guest's inputs with byte-identical content leaves both `compute_guest_freshness(..).fingerprint` and `stale_reason(&spec, &root, &mut ctx)` unchanged — the fingerprint equal to its pre-rewrite value and the reason `None` — after `fresh_ctx` has written the sidecar for the original bytes. `FreshnessSnapshot` has no `newest_mtime` field and `file_mtime` has no caller, so the decision cannot regress to a clock comparison without failing this test. `cargo test -p xtask --bin xtask -- freshness_ignores_mtime_when_input_bytes_are_unchanged 2>&1 | tee target/test-output.log | tail -5`
- **AC-9** `read_opt` separates absent from unreadable. `read_opt` returns `Ok(None)` for a path that does not exist, `Ok(Some(text))` for a readable file, and `Err` whose message names the path for a file of bytes `[0xFF, 0xFE]`. Red on the current tree for the third case, which returns an empty `String`. `cargo test -p xtask --bin xtask -- read_opt_separates_absent_from_unreadable 2>&1 | tee target/test-output.log | tail -5`
- **AC-10** `compact-specs` refuses to digest or delete a packet it could not fully read. Against a fixture `docs/spec_packets/_OLD/01_demo/` whose `packet.spec.md` is the bytes `[0xFF, 0xFE]` and whose `requirements.md` is readable, `run(&workspace, false)` returns 1, the directory `docs/spec_packets/_OLD/01_demo` still exists, and `docs/spec_packets/_OLD/01_demo.md` was never written. Red on the current tree, which returns 0, writes a digest built from `requirements.md` alone, and removes the source directory. `cargo test -p xtask --bin xtask -- run_refuses_to_digest_a_packet_with_an_unreadable_source 2>&1 | tee target/test-output.log | tail -5`
- **AC-N3** One unreadable packet does not stop the healthy ones. Same fixture as AC-9 plus a second packet `_OLD/02_clean/` whose three sources are all valid: `run(&workspace, false)` returns 1, `_OLD/02_clean.md` exists with its design content, `_OLD/02_clean` is gone, and `_OLD/01_demo` is intact — the failure arm is per packet and does not abort the loop. `cargo test -p xtask --bin xtask -- run_digests_healthy_packets_beside_an_unreadable_one 2>&1 | tee target/test-output.log | tail -5`
- **AC-N4** An LLVM-emission probe keeps its classification when a Cargo unit marker is present. `validate_rustc_invocation(REAL_RUSTC_VV, &args(&["--crate-name", "autocfg_probe", "--crate-type=lib", "--emit=llvm-ir", "--error-format=json", "-"]), DriverMode::Ordinary)` returns `info.kind == InvocationKind::Probe`. Red on the current tree, which returns `InvocationKind::Compilation` because `has_cargo_unit_signature` sees `--error-format=json`. `cargo test -p xtask --bin xtask -- llvm_probe_stays_a_probe_when_the_invocation_carries_a_unit_marker 2>&1 | tee target/test-output.log | tail -5`
- **AC-N5** The monotone classification does not over-classify, and the LLVM gate is unchanged. Three assertions in one test: the same arguments as AC-N4 with `src/lib.rs` in place of `-` still return `Err` (LLVM emission for a source-file compilation stays rejected); `args(&["--crate-name", "xtask", "-C", "metadata=unit", "-C", "extra-filename=-unit", "--error-format=json", "src/main.rs"])` in `DriverMode::Ordinary` returns `info.kind == InvocationKind::Compilation` (a real unit build is not a probe); and `args(&["-vV"])` still returns `InvocationKind::Probe` (the loop's own sets survive). `cargo test -p xtask --bin xtask -- probe_classification_does_not_over_classify 2>&1 | tee target/test-output.log | tail -5`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p xtask --bin xtask 2>&1 | tee target/test-output.log` — the whole crate. `xtask` is binary-only and no workspace member depends on it, so this is the packet's full test boundary. The four other edited crates (`slicer-ir`, `slicer-scheduler`, `slicer-sdk`, `slicer-wasm-host`) are covered by the `--all-targets` check above: every edit to them is inside a `#[cfg(test)]` item, and D8's equality rule keeps each constructed value identical field for field, so their suites need no re-run.
- `cargo xtask check-fmt`
- `cargo xtask check-literals` (AC-3)
- `cargo xtask check-test-quality` (AC-5; enforce mode, and `xtask/src/**` plus `crates/*/src/**` are inside the scan)
- `cargo xtask build-guests` then `cargo xtask build-guests --check` — the first run absorbs the fingerprint change D8 describes; the second must exit 0. Judge by exit code, per `AGENTS.md` §Guest WASM Staleness; a `STALE:` line naming `crates/slicer-ir/src/belt.rs` before the rebuild is the expected fingerprint consequence, not a regression.
- `cargo xtask gen-config-docs --check` and `cargo xtask sync-agents --check` — unchanged gates touched only indirectly (both read `xtask/src/main.rs`'s dispatch); they must stay green.

No `cargo test --workspace` run: the packet edits `xtask/` plus `#[cfg(test)]` items in four crates, so a workspace-wide run would prove nothing `-p xtask`, the `--all-targets` check and the two gate runs do not.

## Docs impact

- `docs/21_data_defaults_and_fixtures.md` §7.1 Scanner scope: "inline `#[cfg(test)]` subtrees" becomes the item-level rule — any item gated by `#[cfg(test)]` or `#[cfg(all(test, …))]`, including non-module items and associated functions — and the paragraph records that `#[cfg(any(test, …))]`, `#[cfg(not(test))]` and `cfg_attr(test, …)` stay production, citing §7, item 4 — the `#[cfg(any(test, feature = "test"))]` entry under `## 7. Known blind spots` — as the deliberate record of that exemption. Check: `rg -q 'cfg\(all\(test' docs/21_data_defaults_and_fixtures.md`
- `docs/22_test_quality.md` §5: the R3 row's *Implemented* column gains `let … else` diverge blocks (`silent_exit_arm` applied to `Stmt::Local`), and the false-positive-calibration paragraph drops `let … else` from its "not detected" list while keeping `return Ok(())` there, recording that the `continue`-with-no-log and valued-return calibrations carry over unchanged — and that `xtask/src/properties/executor.rs::property_child_fixture`'s env-gated guard stays undetected, because its condition names an environment variable rather than a fixture lookup, so the paragraph records it as a blind spot of the six-word list rather than as a waivered form. The row names `Stmt::Local` so the detection's implementation site is greppable from the doc. Check: `rg -q 'Stmt::Local' docs/22_test_quality.md && rg -q 'return Ok\(\(\)\)' docs/22_test_quality.md && rg -q 'property_child_fixture' docs/22_test_quality.md`
- `docs/23_controlled_perimeter_builds.md` §In-tree vs fingerprint staleness: verified, not edited — its statement that `build-guests --check` "never compares mtimes" becomes true by construction once `newest_mtime` is gone. Check: `rg -q 'never compares mtimes' docs/23_controlled_perimeter_builds.md`
- `docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`: verified, not edited — R3's detection surface widening is not a change to its Decision (report-vs-enforce) or to its recorded report-mode carve-out. Check: `rg -q 'TEST_QUALITY_ENFORCED' docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`
- `docs/adr/0014-xtask-guest-discovery-via-validated-filesystem-walk.md`: verified, not edited — its revised Decision already dates the mtime model as historical and names the content-fingerprint rule, so D5 removes the last vestige of a rule the ADR has already retired. Check: `rg -q 'per-guest dependency closure' docs/adr/0014-xtask-guest-discovery-via-validated-filesystem-walk.md`

## Open questions

- `[FWD]` **MR-007 versus a recorded calibration.** `docs/22_test_quality.md` §5 currently lists `let … else` under "not detected and stay review-guided". The approved Packet Queue row assigns `MR-007` here as `FIX`, so this packet implements the detection and amends that sentence (Docs impact). The alternative — leave the detector and delete the row from the queue — would re-open an approved decision; the implementer should not take it without the user. If the doc line turns out to encode a deliberate false-positive risk not visible in the source, stop and raise it rather than shipping the detector.
- `[FWD]` **MR-008 and MR-009 have no pre-fix red.** Both are unread values, so no assertion can fail before the deletion; their criteria (AC-7, AC-8) are characterization traps that fail if the dead value returns as an input. The plan says so explicitly rather than dressing a passing test as red-first evidence. If a reviewer requires a red-first test per `FIX` row, these two rows need a user ruling on what the red should be.
- `[FWD]` **Waiver or `..` rest per literal site.** D8 names two sites that must stay exhaustive (`build_with_index`, `fixture_config`) and leaves the rest to the type's `Default` and the assertion's needs, per `docs/21_data_defaults_and_fixtures.md` §6. The gate's own output is authoritative for any site this authoring-time sweep missed; a newly-reported site that is test-only and exhaustive takes the same two-way choice, and the reason names what the exhaustiveness protects.
