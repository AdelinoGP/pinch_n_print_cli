---
packet: rust-audit-remediation_01_ci-gate-fail-closed
status: implemented
---

# Fail-closed `xtask` gates

## Goal

Make every required `xtask` CI, commit, and packaging gate report failure when it cannot form an opinion, instead of reporting green on zero guests, dropped guest manifests, unparseable Rust files, or a missing Orca reference doc — and stop `test --summary-from` from labelling a clean log `FAIL`.

## Why

Seven `xtask` gates share one defect class: an input that the gate cannot read is treated as an input that contained nothing wrong. Each was confirmed on live code during authoring, not taken from the census summary:

- `xtask/src/build_guests.rs::check_command_core_for_mode` computes `code = if stale.is_empty() && divergences.is_empty() { EXIT_FRESH }`. `stale` is filled only by iterating `guests`, so a discovery pass that yields zero guests returns exit `0` — fresh. This is the same false green that perf-vs-orca ticket 71 fixed in `check-literals` and `check-test-quality`, left unfixed on the freshness gate.
- `check_command_in`, `check_command_in_mode`, `sync_locks_command` (`xtask/src/build_guests.rs`), `xtask/src/dist.rs::plan_edition_for_mode_with_features`, and `xtask/src/editions.rs::load_editions_from` all bind `let (guests, _skips) = discover_guests(ws_root)`. `discover_guests` pushes a `SKIP: <rel> (<predicate>)` line for every manifest that fails the shape predicate; **seven of its ten call sites discard it** — the two freshness checks, `sync_locks_command`, both `dist` sites, `editions::load_editions_from`, and one test helper. The three that keep it only print it (`list_command`, `build_all_command_for_mode`) or assert on it in a test. A guest whose `Cargo.toml` stopped matching the predicate therefore leaves the guest set, leaves the artifact unstaged, and leaves `--check` and `dist` green.
- `xtask/src/check_literals.rs::scan_source` and `xtask/src/check_test_quality.rs::scan_source` both do `Err(error) => { eprintln!("xtask: cannot parse {file_label}: {error}"); return Vec::new(); }`. An unparseable file contributes zero findings, so the gate passes. Both modules already carry a zero-file refusal for the sibling case (a scan that saw *no* files); the zero-findings-per-file case is unguarded.
- `xtask/src/test.rs::test_command`'s `--summary-from` arm calls `print_summary(&log_path, false)` and then `return 0`. `print_summary`'s `succeeded` parameter is the test-run status, which `--summary-from` does not have, so it hardcodes `false` and prints `VERDICT: FAIL` for a clean log — while exiting `0` regardless of the verdict, so the mode is unusable as a gate in both directions.
- `xtask/src/gen_config_docs.rs::orca_defaults` returns `BTreeMap::new()` on a read failure of `docs/ORCA_CONFIG_REFERENCE.md`. `render_deviations` then finds no counterpart for any key, so it renders its no-deviation body — the single line `_No numeric default deviates from the OrcaSlicer reference._` — and `run` prints `0 Orca deviation(s)` and exits `0` in `--check` mode whenever doc 15's deviation block already holds exactly that line (`updated == doc`). A missing reference snapshot is therefore indistinguishable from "our defaults all match upstream".
- `xtask/src/sync_agents.rs::lint_canonical_home` validates frontmatter for `.agents/skills/*/SKILL.md` only. `.agents/agents/*.md` is never linted, and `parse_frontmatter` inserts into a `BTreeMap`, so a duplicate `name:` or `description:` key silently resolves last-wins. The non-`--check` `sync_agents()` path *does* require both keys, so the lint accepts a canonical agent body that the mirror generator then rejects.

This is one coherent slice because none of the seven changes what any gate asserts about the tree; they change only what a gate does when it cannot read the tree. It lands first in the program (`docs/specs/rust-audit-remediation-plan.md` Packet Queue row #1) so every later remediation packet runs under gates that can report failure.

**Two premises the census did not record, both grounded during authoring:**

1. **A blanket "any skip is fatal" would red the tree on day one.** `crates/slicer-wasm-host/test-guests/witness/Cargo.toml` is a root-workspace helper crate colocated under the test-guest walk root: no `[lib]` table, no `cdylib`, no `wit-bindgen`. It is the single skip `discover_guests` produces today, and it is not a broken guest. `MR-003`'s fix therefore classifies skips rather than promoting all of them (D2).
2. **`ADR-0014` states the opposite of a blanket rule.** Its Decision says failing candidates "surface as `SKIP:` lines (informational, not fatal)". The fix is conformant only as a recorded refinement of that sentence, quoting the one non-guest that motivated it (D2, and the ADR amendment in Docs impact).

## Scope

- In:
  - A zero-guest refusal in `check_command_core_for_mode` folding into `EXIT_INFRA_ERROR`.
  - A classified skip record from `discover_guests`, an explicit non-guest roster, and a fatal-skip refusal in the two freshness checks, `--sync-locks`, `dist` planning, and `editions` loading.
  - A per-file parse-failure channel in `check_literals` and `check_test_quality` that fails the gate.
  - A log-derived verdict for `test --summary-from`, and its exit code.
  - A fallible `orca_defaults` with a zero-key refusal.
  - Agent-frontmatter linting and duplicate-key rejection in `sync_agents --check`.
- Out:
  - `crates/slicer-wasm-host/test-guests/witness` is **not** relocated. Moving it is a production-path move touching `crates/slicer-wasm-host/Cargo.toml`, `crates/slicer-runtime/Cargo.toml` and `crates/slicer-macros/tests/binding_surface_tdd.rs`; this packet only records it as a sanctioned non-guest (D2).
  - Default `build-guests` (the freshness-aware rebuild path, no `--force`) inherits the fail-closed refusal: `build_command` delegates to `check_command_in`, so a fatal discovery skip or zero guests aborts with `EXIT_INFRA_ERROR` (3) in `build_command_with` before any rebuild (PD-4). `--force` (`build_all_command_for_mode`) keeps printing classified skips to stderr and does not gain a failure. `build-guests` is not a gate: `cargo xtask test` aborts before it on `EXIT_INFRA_ERROR` (`xtask/src/test.rs::handle_guest_freshness_with`).
  - `build-guests --list` keeps exit `0` with skips on stderr. It is an inspection command, not a gate.
  - The AST blind spots `MR-004`, `MR-007`, `MR-008`, `MR-014`, `MR-016` and the `compact-specs` / `rustc_driver` hardening: Packet #3.
  - `check-test-quality` gaining a CI job. The gate is enforced locally and by `cargo xtask test`'s preflight (ADR-0065); wiring it into `.github/workflows/ci.yml` is a separate decision.
  - `CLAUDE.md`'s stale "report mode" sentence. `CLAUDE.md` is generated from `AGENTS.md` by `cargo xtask sync-agents` and gitignored; this packet regenerates the mirror rather than editing it.
  - Any change to what a gate asserts about a readable tree. No existing check is weakened.

## Depends on

None.

## Design notes

No OrcaSlicer parity or guest-WASM surface is touched; `xtask` is a binary crate (`xtask/src/main.rs`, no `lib` target) that no workspace member depends on, so `cargo test -p xtask` is the whole blast radius. Test target for every criterion is `--bin xtask`; `xtask/tests/` does not exist and all tests are inline `#[cfg(test)]` modules.

### D1. One exit-code vocabulary, applied consistently

`AGENTS.md` §Guest WASM Staleness defines the contract: `0` (`EXIT_FRESH`) fresh, `1` (`EXIT_STALE`) stale, `3` (`EXIT_INFRA_ERROR`) "could not form an opinion". Every refusal below is a could-not-form-an-opinion case, so every refusal uses the code its own module already publishes:

| Gate | Refusal code | Existing precedent in the same module |
|---|---|---|
| `build-guests --check`, `--accelerated --check` | `EXIT_INFRA_ERROR` (3) | wasm-tools missing, unusable canonical set |
| `build-guests --sync-locks` | non-zero | its own failure path |
| `dist` | `1` via `Result` → `dist_command`'s `Err` arm | unknown edition, unknown module |
| `check-literals`, `check-test-quality` | `1` | zero-file refusal |
| `gen-config-docs` | `2` | unreadable doc, splice failure |
| `sync-agents --check` | `1` | existing violation path |
| `test --summary-from` | `1` on a red log | new; `AGENTS.md` line 90 documents the mode without an exit contract |

`EXIT_INFRA_ERROR` for a zero-guest or fatal-skip discovery is load-bearing beyond the freshness gate: `xtask/src/test.rs::handle_guest_freshness_with` aborts the test run on `EXIT_INFRA_ERROR` and rebuilds on `EXIT_STALE`. Returning `EXIT_STALE` there would send `cargo xtask test` into a pointless rebuild of a guest the walker could not see.

### D2. `discover_guests` reports a classified skip; the default is fatal

`pub struct GuestSkip { pub manifest: String, pub reason: String, pub fatal: bool }`, returned as `pub fn discover_guests(ws_root: &Path) -> (Vec<GuestSpec>, Vec<GuestSkip>)`. `manifest` is the workspace-relative forward-slash path the current code already builds into `rel`; `reason` is the predicate sentence without the `SKIP: ` prefix.

Classification, in `discover_guests`, evaluated before the shape predicate:

```rust
/// Directories under a guest walk root that hold a `Cargo.toml` but are
/// membership root-workspace helper crates, not WASM guests. Anything not
/// listed here that fails the guest shape predicate is a broken guest.
const NON_GUEST_DIRS: &[(&str, &str)] = &[(
    "crates/slicer-wasm-host/test-guests/witness",
    "root-workspace helper crate (rlib, no cdylib, no wit-bindgen); colocated under the test-guest root, not a guest",
)];
```

- A manifest at a non-roster path that fails any predicate → `fatal: true`. This includes `modules/core-modules/<dir>/wit-guest/Cargo.toml` at every predicate, read errors, and TOML parse errors. The path itself is the guest claim.
- A manifest whose directory is on `NON_GUEST_DIRS` → `fatal: false`, emitted as `NOT-A-GUEST: <rel> (<reason>)` rather than `SKIP:`. Unlisted, and therefore fatal, by default.
- **Rejected alternative — derive the classification from the shape predicate.** Two derivations are available and both fail:
  - *"Declares `cdylib` ⇒ guest claim."* Silently downgrades a real guest whose `[lib].crate-type` lost `cdylib`, because that is exactly what the one non-guest looks like.
  - *"Has a `[workspace]` sentinel ⇒ guest claim."* Measured on the tree: **27 of the 44** discovered test guests carry no `[workspace]` sentinel (`custom-paint-*-guest`, `preparation-*-guest`, `sdk-*-guest`, `whole-print-input-*`, `dispatch-prepass-*`, `lightning-portability-guest` and others), so this rule would make a broken guest informational for the majority of the tree. `guest_owns_lockfile` uses the sentinel for a *different* question (who owns the lockfile) and must not be reused here.

  A roster that a reviewer can diff, with the reason inline, is the only classification that keeps every real guest fatal. Its own staleness is bounded by AC-N4.
- One shared message builder, `pub fn fatal_skip_error(skips: &[GuestSkip]) -> Option<String>`, so `check`, `--sync-locks`, `dist` and `editions` cannot drift. Returns `None` when no skip is fatal; otherwise one line per fatal skip, `"guest discovery failed for <manifest>: <reason>"`, joined by `"; "`.

**Ordering: `dist` checks its own discovery, then delegates.** `plan_edition_for_mode_with_features` (`xtask/src/dist.rs`) currently begins with `editions::load_editions(ws_root)?` and only calls `discover_guests` after the edition lookup and its unknown-edition arm. `load_editions` reaches `discover_guests` through `load_editions_from`, so once `editions` has its own refusal, a `dist` check kept where the function binds `discover_guests` today can never fire: the callee's `Err` is already on the way out, and AC-4 would be pinning `editions`' refusal twice while claiming to pin `dist`'s. `dist` therefore takes its `discover_guests` result at the top of the function and refuses there before delegating (the `fatal_skip_error` builder above, same message), and `editions` keeps its own check inside `load_editions_from`, because `load_editions` is the public loader whose contract — "these editions name real modules" — has to hold on its own and cannot borrow `dist`'s ordering. Two consequences, both intended: the `dist` refusal is reachable and falsifiable at its own call site (AC-4 pins it with a fixture whose editions config would otherwise fail differently), and on a tree that is both fatally skipped and carrying a malformed `dist/editions.toml` the skip error wins. Both are `Err` → exit `1` through `dist_command`'s existing arm, so no exit-code contract moves.

### D3. `check_command_core_for_mode`: where the two refusals sit

Order, and the reasons not to reorder:

1. `wasm_tools` result — unchanged.
2. canonical result — unchanged.
3. **new:** zero-guest refusal. `guests.is_empty()` → one line to `out`, `check: error: zero guests discovered under <workspace root>; refusing to report fresh`, mirroring the wording of the two existing zero-file refusals in `check_literals` and `check_test_quality`, then `return CheckOutcome { stale: Vec::new(), code: EXIT_INFRA_ERROR }`.
4. **new:** fatal-skip refusal, before lock divergence. A tree with a broken guest must not reach the per-guest loop, and the message must not be buried under `LOCK-DIVERGENCE:` lines. Emits `fatal_skip_error(&skips)`'s message as one line to `out`, then the same `EXIT_INFRA_ERROR` return.
5. lock divergence, then the per-guest loop — unchanged.

Placement after the two probes is deliberate: a tree that is both poisoned *and* missing `wasm-tools` reports the toolchain error first, which keeps the documented `wasm-tools missing ⇒ infrastructure error` contract as the first thing a reader sees. Both paths exit `3`, so the gate fails closed either way.

Both new refusals write to `out` — the writer `check_command_core_for_mode` already takes — rather than to `eprintln!`, because `out` is the function's report channel and the only channel a unit test can read (D9). The sibling `wasm-tools` and canonical arms keep their `eprintln!` untouched: this packet does not change a path the gate already handles.

#### D3.1 The skips must survive all three call layers

`check_command_core_for_mode` gains `skips: &[GuestSkip]` immediately after `guests`. Adjacency is the point: the two halves of one `discover_guests` result sit together, so a surviving `let (guests, _skips)` stops compiling in every wrapper. The item already carries eight parameters; the existing `#[allow(clippy::too_many_arguments, clippy::type_complexity)]` stays.

The ordinary freshness path is `check_command_in` → `check_command_core` → `check_command_core_for_mode`, and the skips have to survive all three:

| Layer | Change |
|---|---|
| `check_command_in` | `let (guests, skips) = discover_guests(..)`, pass `&skips` through — not `&[]`. |
| `check_command_core` | gains `skips: &[GuestSkip]` in the same position and forwards it; its only remaining job is defaulting `GuestBuildMode::Ordinary`. |
| `check_command_in_mode` | the same binding swap; it already calls `check_command_core_for_mode` directly. |
| `check_command_with` | test-only entry; keeps its five parameters and passes `&[]`, so its four existing call sites do not change. |

A literal `&[]` is therefore correct in exactly one place, `check_command_with`. Routed any other way, AC-2 is unreachable on the path `cargo xtask build-guests --check` and `cargo xtask test`'s preflight both take.

`check_command_in` also hardcodes `&mut std::io::stdout()`, which leaves AC-2's message assertion nothing to read. Split it: a private `fn check_command_in_out(ws_root: &Path, inv: &Invocation, out: &mut dyn std::io::Write) -> CheckOutcome` holds the body and `check_command_in` becomes a two-line wrapper passing `&mut std::io::stdout()`. This mirrors the `#[cfg(test)] check_command_with` seam already in the module, minus the `cfg`: the wrapper uses it in production, so nothing is dead.

### D4. AST gates: a parse failure is a finding, never an empty finding list

`check_literals::scan_source` and `check_test_quality::scan_source` change from `Vec<Violation>` to `Result<Vec<Violation>, String>`, the `Err` carrying the complete `<label>: <syn error>` line, so the caller prints rather than re-deriving.

- `check_literals::run_with` accumulates an `unparseable: Vec<String>` beside `violations`, writes each to `out` as `check-literals: error: cannot parse <label>: <err>`, and returns `1` when it is non-empty — **before** the `violations.is_empty() || report` fallthrough.
- `check_test_quality::scan_violations` changes from `Option<Vec<Violation>>` to `Result<Vec<Violation>, ScanFailure>` with `#[derive(Debug, PartialEq, Eq)] enum ScanFailure { NoFiles, Unparseable(Vec<String>) }`. The `Debug` is required, not cosmetic: three existing tests unwrap `scan_violations(..).expect(..)`, and `Result::expect` needs `E: Debug`. `run_with` keeps the current zero-file arm verbatim under `ScanFailure::NoFiles` and gains the `Unparseable` arm with the same `return 1`.

Report mode is deliberately *not* exempt, matching the existing zero-file guards' recorded rule ("report mode downgrades real findings, never a missing scan", `xtask/src/check_test_quality.rs::run` and `docs/21_data_defaults_and_fixtures.md`): `--report` exists to let a remediation wave keep committing while findings burn down, not to hide a file the scanner never read. AC-N2 pins this arm.

This is a refinement of two recorded decisions, and it is the same shape as the `ADR-0014` refinement in D2. `ADR-0065`'s Decision says the gate "prints findings and exits 0" in report mode, with enforce mode the single promotion point (`TEST_QUALITY_ENFORCED`); the existing zero-file guard already carves "a missing scan" out of that sentence without saying so. AC-N2 extends the same carve-out to a file the scanner could not parse, and the ADR records it in Docs impact rather than in a rewritten Decision. `ADR-0014` governs the other half of this packet — what a `SKIP:` line means (D2) — so the two ADRs are amended separately for the two separate refinements.

Both gates gain a writer seam so the refusal line is assertable: a new `fn run_with(ws, report, path_filters, out: &mut dyn std::io::Write) -> i32` holds the body of each `run`, and `run` becomes `run_with(ws, report, path_filters, &mut std::io::stdout())`. `run` keeps its exact signature because it has callers this packet must not churn: `xtask/src/main.rs` twice and `xtask/src/test.rs::test_command`'s preflight — and eleven existing test call sites that assert only on the return code (AC-7). Findings, the closing summary and the new `cannot parse` line all write to `out`; the two pre-existing `eprintln!` diagnostics (zero-file refusal, per-file read error) stay where they are.

### D5. `test --summary-from`: verdict from the log, exit code from the verdict

Extract one pure predicate and call it from both arms:

```rust
/// Whether a test log is green. `run_succeeded` is the child's status on the
/// `--summary` path; `None` means decide from the log alone (`--summary-from`).
fn log_is_green(content: &str, run_succeeded: Option<bool>) -> bool
```

Green iff, for `Some(ran)`: `ran` is true and the log carries no failure evidence. For `None`: at least one `test result:` line exists, every such line reports `0 failed`, and no failure block header (`---- <name> stdout ----`), bare panic line, or process-failure detail is present. The three collectors are the ones `print_summary` already uses — the `---- … stdout ----` block scan, `collect_bare_panics`, and `collect_process_failure_details` — reused, not reimplemented. A log with no `test result:` line is never green — that is the build-failure-before-tests case the existing note at `print_summary` already names.

The report itself becomes a pure function of the log text, so the printed line and the returned verdict are provably the same decision (D9):

```rust
/// Write the whole summary report to `out` and return the verdict it printed.
fn render_summary(content: &str, succeeded: Option<bool>, out: &mut dyn std::io::Write) -> bool
```

`render_summary` takes the log *content*, not a path: it does no I/O beyond `out`, so one unit test over a `Vec<u8>` sink pins both halves. `print_summary(log_path: &Path, succeeded: Option<bool>) -> bool` keeps the file read, keeps its `could not read log` arm returning `false`, and delegates the rest to `render_summary(&content, succeeded, &mut std::io::stdout())`.

The `--summary-from` arm calls `print_summary(&log_path, None)` and becomes `return if verdict { 0 } else { 1 }`. The `--summary` arm passes `Some(ran)` and keeps returning the child's `exit_code` unchanged, so a red child stays red regardless of the printed line.

### D6. `orca_defaults` distinguishes "no reference data" from "no differences"

`fn orca_defaults(ws: &Path) -> Result<BTreeMap<String, f64>, String>`: `Err` naming `docs/ORCA_CONFIG_REFERENCE.md` and the I/O error on read failure, and `Err` naming the same path when the file parses but yields zero keys — the shape-drift signature (a table-format change would otherwise read as "no deviations"). `run` maps `Err` to `eprintln!("xtask gen-config-docs: {e}")` and `return 2`, in the same shape as its existing `module_rows` / `host_rows` arms. An empty *deviation list* stays legal: that means every key matched, and it is reached only with a non-empty reference map. It is not rendered as nothing — `render_deviations` returns the sentinel line `_No numeric default deviates from the OrcaSlicer reference._` (trailing newline included) for an empty row set, so AC-11 asserts that literal and never `is_empty()`.

### D7. `sync_agents --check`: the two lints the canonical home is missing

1. **Duplicate frontmatter keys.** Add `fn duplicate_frontmatter_keys(content: &str) -> Vec<(usize, String)>` (file line numbers: the opening `---` is line 1, matching the harness-marker lint's `line_no + 1`) beside `parse_frontmatter`, and call it for both skills and agents. Reported as `<path>:<line>: duplicate frontmatter key <key>`.
2. **Agent frontmatter.** Walk `.agents/agents/*.md` and require the two keys the `sync_agents()` generator already rejects a body for — `name` and `description` — plus `name` equal to the file stem, so the mirror filename `dst_dir.join(format!("{name}.md"))` matches the canonical one instead of silently renaming it.

`parse_frontmatter` keeps returning `Option<BTreeMap<String, String>>`. It is used by `sync_skills`/`sync_agents`, and widening it to a `Result` would force three unrelated call sites to change for no behavioural gain; the duplicate scan is additive. AC-12 pins that the lint and the generator agree.

`lint_canonical_home` also builds its whole `Vec<String> violations` locally and prints it, so nothing a test can see carries the message. Split it the same way as D4: `fn canonical_home_violations(ws: &Path) -> Vec<String>` holds the body, and `lint_canonical_home(ws: &Path) -> i32` prints them and returns `0`/`1`. `lint_canonical_home`'s signature and both its arms stay exactly as they are, so the three existing tests that call it and assert only on the code (AC-12's "unchanged" half) need no edit, and AC-12/AC-N1 assert on the returned lines.

### D8. Test-discipline notes for the new tests

- All new tests are inline `#[cfg(test)]` modules in the module they cover; `xtask/tests/` does not exist, so no aggregator `mod` line is needed (docs/spec_packets/README.md gotcha 4 does not apply).
- `xtask/src/**` is inside `check-test-quality`'s enforce-mode scan and outside `check-literals`' scan. New fixtures therefore need `// test-quality:` waivers, not `// exhaustive:` ones.
- R3 fires on `if`-on-a-fixture-lookup ending in a bare `return` inside a `#[test]` fn. Reuse the existing `TempDir` fixtures in each module (`xtask/src/check_literals.rs`, `xtask/src/check_test_quality.rs`, `xtask/src/sync_agents.rs`) instead of adding an `exists()`-gated skip.
- `MR-002`/`MR-003` fixtures build on the existing `TempDir`, `memo_guest`, `fresh_ctx` and `MEMO_WIT` helpers in `xtask/src/build_guests.rs`'s test modules.

### D9. Asserting on printed text: an injected writer, never captured stdio

Every acceptance criterion below that says a gate "prints" something is pinned by a writer the test owns. There is no other way to do it in this crate, and the packet records the alternatives it rejected so a later reader does not reintroduce an unfalsifiable assertion.

- **`xtask` has no stdio capture.** `rg 'set_output_capture|capture_stderr|gag::' xtask/` is empty; there is no dev-dependency that captures `print!`/`eprintln!`, and adding one to observe a diagnostic would be a heavier change than the diagnostic is worth.
- **A subprocess test is not available either.** `env!("CARGO_BIN_EXE_xtask")` is set only for integration tests, benches and examples — not for a `#[cfg(test)]` module compiled into the binary. `xtask/tests/` does not exist, and creating it would contradict the crate's inline-test-only layout (D8) and move every new test out of the enforce-mode scan's coverage. `std::env::current_exe()` inside a unit test is the test harness, not the CLI.
- **So the seam is a writer.** The crate already does this: `check_command_core_for_mode` takes `out: &mut dyn std::io::Write` and its tests read a `Vec<u8>`. This packet extends that idiom to `check_command_in` (D3.1), `render_summary` (D5), both AST gates' `run_with` (D4) and `canonical_home_violations` (D7).
- **The rule for streams.** A line this packet introduces, or that an AC must read, goes to the injected writer; a line the packet does not change keeps its current stream and its current assertions. That is why the new `cannot parse` refusals write to `out` while the pre-existing zero-file refusal stays on `eprintln!`, and why `sync_locks_command`'s refusal text is not asserted at all: `fatal_skip_error` is the single message builder for all four fatal-skip sites (D2), so its message is proven once in AC-2 rather than four times through four unwritable streams. The two `Result`-returning gates need no stream at all — AC-4 compares `load_editions`' and `plan_edition`'s `Err` against that same builder, and AC-10/AC-N3 compare `orca_defaults`' `Err` against the path it must name, which is why `dist`, `editions` and `gen-config-docs` gain no writer seam.

## Acceptance criteria

- **AC-1** `build-guests --check` fails closed on zero guests. `check_command_core_for_mode` over an empty guest list with a usable `wasm-tools` result, a usable canonical model and an empty skip list returns `EXIT_INFRA_ERROR` (3), not `EXIT_FRESH`, and the `out` sink it was handed holds exactly one line that names the workspace root and contains `zero guests`. The test reads the sink, not the console (D9). `cargo test -p xtask --bin xtask -- check_refuses_fresh_when_it_discovered_zero_guests 2>&1 | tee target/test-output.log | tail -5`
- **AC-2** A broken guest is fatal on the freshness gate, through the real discovery path. A fixture workspace holding one discoverable guest plus one non-roster manifest that fails a shape predicate, checked by `check_command_in_out` with a stub `Invocation` (the `Invocation::with_parts` shape `canonical_world_model_is_parsed_once_per_invocation` already builds, so no real `wasm-tools` probe is needed), returns `EXIT_INFRA_ERROR`; the `out` sink's text contains the manifest path and the predicate sentence, and equals `fatal_skip_error`'s output for the skips `discover_guests(&fixture)` produces — so the shared message builder and the emitted line cannot drift. The guest may be stale: the refusal precedes the per-guest loop, so a missing guard would yield `EXIT_STALE` and the assertion still discriminates. The guest must exist, though, or the zero-guest arm would fire and the test would pass for the wrong reason. `cargo test -p xtask --bin xtask -- check_refuses_fresh_on_a_fatal_discovery_skip 2>&1 | tee target/test-output.log | tail -5`
- **AC-3** The one sanctioned non-guest stays informational. `discover_guests` against the real workspace root returns exactly one skip with `fatal: false`, whose `manifest` is `crates/slicer-wasm-host/test-guests/witness/Cargo.toml`, and `fatal_skip_error` over the skips it returns is `None` — so no freshness, `--sync-locks`, `dist` or `editions` arm can refuse this tree. `cargo test -p xtask --bin xtask -- witness_is_the_only_sanctioned_non_guest 2>&1 | tee target/test-output.log | tail -5`
- **AC-4** `dist` and `editions` each refuse a fatal skip at their own gate, and each refusal is falsifiable on its own fixture. Both fixtures are a `TempDir` holding one non-roster manifest that fails a shape predicate — `crates/slicer-wasm-host/test-guests/broken/Cargo.toml` with no `[lib].crate-type = ["cdylib"]` — so `discover_guests` yields one skip with `fatal: true` and zero guests. The expected message in both halves is `fatal_skip_error(&discover_guests(&fixture).1)`, compared with `assert_eq!`, so the shared builder is pinned at each gate rather than merely "some error".
  - **`editions` half.** Fixture A carries a well-formed `dist/editions.toml` whose only edition names no modules (`[edition.developer]` with `integrate_all = false` and `integrated_modules = []`), so `validate_edition_names` has nothing to reject and `load_editions(&fixture_a)` would return `Ok` with the guard missing. It must return `Err`, equal to the fixture's `fatal_skip_error` output. Test `editions::tests::load_editions_refuses_a_fatal_discovery_skip`, in `xtask/src/editions.rs`'s inline module (D8).
  - **`dist` half.** Fixture B is the same tree with a *malformed* `dist/editions.toml` — `[edition.developer]` with `integrate_all = false` and no `integrated_modules` — which `load_editions` rejects as `dist/editions.toml: edition 'developer' has invalid integrated_modules`. `plan_edition(&fixture_b, "developer")` must return `Err` equal to the fixture's `fatal_skip_error` output, and **not** that config message. That asymmetry is the whole point: it proves `plan_edition_for_mode_with_features` checks its own discovery *before* delegating to `editions::load_editions` (D2, Step 4). With the guard absent — or left where the function binds `discover_guests` today, after `load_editions` — the config error decides the fixture and the assertion fails, so the test cannot pass for the callee's reason. Test `dist::tests::dist_plan_refuses_a_fatal_discovery_skip`, in `xtask/src/dist.rs`'s inline module; each module keeps its own fixture builder and `TempDir`, as `check_literals`, `check_test_quality` and `sync_agents` already do.
  - **Verify.** `cargo test -p xtask --bin xtask -- dist_ 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p xtask --bin xtask -- editions_ 2>&1 | tee target/test-output.log | tail -5`
- **AC-5** `check-literals` fails on an unparseable file. `run_with` over a fixture workspace whose single enforced test file is not valid Rust returns `1`, and the `out` sink holds one `check-literals: error: cannot parse <label>:` line naming the file and **no** `0 violation(s)` summary — both halves read from the sink, so the "does not print a pass summary" clause is falsifiable. `cargo test -p xtask --bin xtask -- check_literals_refuses_to_pass_on_an_unparseable_file 2>&1 | tee target/test-output.log | tail -5`
- **AC-6** `check-test-quality` fails on an unparseable file. `run_with` over the same shape of fixture returns `1` with one `cannot parse` line naming the file in its sink, and `scan_violations` returns `Err(ScanFailure::Unparseable(..))` whose payload carries that same `<label>: <error>` string. `cargo test -p xtask --bin xtask -- check_test_quality_refuses_to_pass_on_an_unparseable_file 2>&1 | tee target/test-output.log | tail -5`
- **AC-7** Both AST gates still pass a parseable tree. The existing zero-file and clean-tree self-tests stay green unchanged — in `xtask/src/check_literals.rs`: `refuses_to_pass_when_enforced_scan_is_empty`, `refuses_to_pass_when_path_filters_match_nothing`, `minimal_clean_workspace_still_passes`; in `xtask/src/check_test_quality.rs`: `refuses_to_pass_when_enforced_scan_is_empty_even_in_report_mode`, `refuses_to_pass_when_path_filters_match_nothing`, `minimal_clean_workspace_still_passes` — and `check-test-quality`'s zero-file arm is now `ScanFailure::NoFiles`. `cargo test -p xtask --bin xtask -- refuses_to_pass_when 2>&1 | tee target/test-output.log | tail -5` and `cargo test -p xtask --bin xtask -- minimal_clean_workspace_still_passes 2>&1 | tee target/test-output.log | tail -5`
- **AC-8** `--summary-from` reports the log's own verdict. `log_is_green` is `true` for a log whose only `test result:` line reads `0 failed`, and `false` for a log with `1 failed`, for an empty file, and for a log holding only `error: could not compile`. `render_summary(content, None, &mut sink)` writes `VERDICT: PASS` into the sink exactly when it returns `true` — one call, one assertion covering both halves, so the printed line and the verdict cannot disagree. `cargo test -p xtask --bin xtask -- summary_verdict_is_derived_from_the_log 2>&1 | tee target/test-output.log | tail -5`
- **AC-9** `--summary-from`'s exit code follows its verdict. `test_command` on a workspace with a red log at `target/test-output.log` returns `1`; on the same workspace with a green log it returns `0`. The `--summary` arm's return expression stays the child's `exit_code`, untouched by this packet, so a red child run is still never `0`. `cargo test -p xtask --bin xtask -- summary_from_exit_code_follows_the_verdict 2>&1 | tee target/test-output.log | tail -5`
- **AC-10** `gen-config-docs` fails on a missing Orca reference, at the arm that owns it. `run` returns `2` three times before `orca_defaults` (the doc-15 read, `module_rows`, `host_rows`) and once more from a failed `splice`, so the fixture satisfies every one of those arms and an exit `2` can only be the new `orca_defaults` arm: `docs/15_config_keys_reference.md` exists and carries all three `BEGIN/END GENERATED` marker pairs; `modules/core-modules/` exists as an empty directory (`module_rows` fails on an absent one); `docs/config/host-keys.toml` carries one `[speeds]` row, `outer_wall_speed = { default = 60.0, range = ">= 0" }` (`host_rows` fails on zero rows). The fixture's doc-15 blocks are generated with the module's own `splice` + `render_table` + `render_deviations` from that same data — base document the six marker lines, then `render_table(&modules, true, "Module")`, `render_table(&hosts, true, "Source")` and `render_deviations(&all, &expected)` spliced in — so the doc is current by construction and the deviation block holds `render_deviations`'s real no-deviation body, `_No numeric default deviates from the OrcaSlicer reference._` (AC-11). Both owner headers have to be the ones `run` passes; a wrong header makes the doc subtly stale, and stale is exit `1`, not `0`, which is why the positive control below is the assertion that the scaffolding is right.
  - `orca_defaults(&fixture)` with `docs/ORCA_CONFIG_REFERENCE.md` absent returns `Err` whose message names `docs/ORCA_CONFIG_REFERENCE.md`.
  - `run(&fixture, true)` returns `2`.
  - **Positive control on the same fixture:** adding a reference doc holding one matching row — `| "outer_wall_speed" | Outer wall speed | coFloat | 60 | mm/s | comAdvanced | … | ✅ |`, whose default equals the fixture host row's — makes `run(&fixture, true)` return `0`. The two runs differ in exactly one file, so the `2` is the `orca_defaults` arm and not an earlier one, and the `0` is the proof that the fixture is valid for every arm above it. Without that control the exit code alone would be satisfied by a tree that is simply missing doc 15.
  - The message is asserted on `orca_defaults`'s `Err`, not on `run`'s stderr: `run` reports through `eprintln!`, like the neighbouring `module_rows` / `host_rows` arms, and this packet adds no writer seam to `run` because no criterion reads that line (D9). `cargo test -p xtask --bin xtask -- gen_config_docs_refuses_to_pass_on_a_missing_orca_reference 2>&1 | tee target/test-output.log | tail -5`
- **AC-11** `gen-config-docs` still renders real deviations. `deviations_flag_numeric_mismatch` and `deviations_flag_boolean_mismatch` stay green, and the agreeing-map half of the boolean test is tightened from "the key is absent" to exact equality with the string `render_deviations` actually returns when no row deviates: `assert_eq!(render_deviations(&refs, &orca_agrees), "_No numeric default deviates from the OrcaSlicer reference._\n")`. That body is one italic sentence plus a newline, **not** an empty string, so the assertion is `assert_eq!` against that literal and never `is_empty()` — pinning the real renderer keeps AC-10's and AC-N3's "renders no deviations" arm from being confused with "renders nothing". `cargo test -p xtask --bin xtask -- gen_config_docs::tests::deviations 2>&1 | tee target/test-output.log | tail -5`
- **AC-12** `sync-agents --check` lints agent frontmatter. `canonical_home_violations` over a fixture `.agents/agents/demo.md` missing `description`, or whose `name` differs from its file stem, returns a line naming the file and the missing or mismatching key; with both keys present and matching it returns no line, and `lint_canonical_home` returns `0`/`1` in step with that list. `cargo test -p xtask --bin xtask -- lint_flags_agent_frontmatter_gaps 2>&1 | tee target/test-output.log | tail -5`
- **AC-13** `--sync-locks` refuses a fatal skip, and a sanctioned non-guest does not trip it. (Step 3.) `sync_locks_command` over a fixture holding one discoverable guest whose `Cargo.lock` is pre-seeded with marker bytes plus one non-roster manifest that fails a shape predicate returns `1`, and that `Cargo.lock` is byte-identical afterwards — the refusal fires before any lockfile is removed or regenerated, so no `cargo generate-lockfile` is ever spawned. Over a fixture holding only a `witness`-shaped manifest at the roster path it returns `0`, the documented success code, so the single skip the real tree produces cannot redden the path. The refusal's message text is `fatal_skip_error`'s and is proven once in AC-2 (D9), so this AC asserts the code and the untouched lockfile, not a stderr string. `cargo test -p xtask --bin xtask -- sync_locks_ 2>&1 | tee target/test-output.log | tail -5`
- **AC-N1** Duplicate frontmatter keys are rejected in both trees. A `SKILL.md` and an agent body each carrying `name:` twice produce a `duplicate frontmatter key` line naming `name` and the second occurrence's line number — the file line number, counting the opening `---` as line 1, the same convention as the existing harness-marker lint's `line_no + 1` (so `---\nname: a\nname: b\n---` reports line 3) — from `canonical_home_violations`, for both the skills and the agents walk. `cargo test -p xtask --bin xtask -- lint_rejects_duplicate_frontmatter_keys 2>&1 | tee target/test-output.log | tail -5`
- **AC-N2** Neither AST gate is silent in report mode. `check_literals::run_with` and `check_test_quality::run_with` with `report = true` over an unparseable file both return `1`, and each sink holds its `cannot parse` line — so `--report` cannot be used to hide a file the scanner never read. `cargo test -p xtask --bin xtask -- report_mode_does_not_hide_an_unparseable_file 2>&1 | tee target/test-output.log | tail -5`
- **AC-N3** A zero-key reference map is not "no deviations". AC-10's fixture again, including its valid doc 15, its empty `modules/core-modules/` and its one host row, so `run` reaches `orca_defaults`; the one change is that `docs/ORCA_CONFIG_REFERENCE.md` exists and carries only rows whose type column does not start with `co` — `| "layer_height" | Layer height | int | 0.2 | mm | comAdvanced | … | ✅ |`, which `orca_defaults` skips. The file is present and parses, and the map is still empty. `orca_defaults(&fixture)` returns `Err` naming `docs/ORCA_CONFIG_REFERENCE.md`, and `run(&fixture, true)` returns `2` — while AC-11's agreeing-map case, with a non-empty reference map, renders the sentinel line and exits `0`. Those two must not collapse into one another: a zero-key map is a shape drift, an all-matching map is a result. `cargo test -p xtask --bin xtask -- gen_config_docs_distinguishes_absent_reference_from_no_deviations 2>&1 | tee target/test-output.log | tail -5`
- **AC-N4** Every `NON_GUEST_DIRS` entry is real and really is not a guest. For each roster entry: the path exists under the workspace root, its `Cargo.toml` parses, and it declares no `cdylib` crate-type. A stale or wrong entry fails this test rather than silently exempting a real guest. `cargo test -p xtask --bin xtask -- non_guest_roster_matches_the_tree 2>&1 | tee target/test-output.log | tail -5`
- **AC-N5** The lock-divergence contract is unchanged and still provable. `lock_divergence_is_stale_not_infra_error` supplies a fresh guest so the divergence arm — not the new zero-guest arm — decides the code, and still asserts `EXIT_STALE` and `assert_ne!(code, EXIT_INFRA_ERROR)`. `cargo test -p xtask --bin xtask -- lock_divergence_is_stale_not_infra_error 2>&1 | tee target/test-output.log | tail -5`

## Verification

Run each `cargo test` line as `mkdir -p target && <line>`. A run counts only with a non-zero pass count (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p xtask --bin xtask 2>&1 | tee target/test-output.log` (the whole crate: `xtask` is a binary-only crate no workspace member depends on, so this is the packet's full boundary)
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality` (enforce mode; the packet edits `xtask/src/**`, which is inside the scan)
- `cargo xtask build-guests --check; echo "exit=$?"` (must be `0` — AC-3 and AC-N4 are what stop the new refusals from reddening a clean tree)
- `cargo xtask gen-config-docs --check`
- `cargo xtask sync-agents --check`
- `cargo xtask dist --edition developer --plan` (the packaging path AC-4 hardens)
- `cargo xtask sync-agents` then confirm `CLAUDE.md` matches the edited `AGENTS.md` (the mirror is gitignored; this only refreshes the local copy)

No `cargo test --workspace` run: the packet touches only `xtask/`, which no workspace member depends on, so a workspace-wide run would prove nothing this crate's suite does not.

## Docs impact

- `AGENTS.md` §Guest WASM Staleness: the exit-`3` causes gain "zero guests discovered" and "a guest manifest failed the shape predicate", and the `build-guests --check` paragraph gains the fatal-skip rule. Check: `rg -q 'zero guests' AGENTS.md && rg -q 'failed the guest shape predicate' AGENTS.md`
- `AGENTS.md` `cargo xtask test --summary-from` line: gains its exit contract (red log ⇒ `1`). Check: `rg -q 'summary-from.*exit' AGENTS.md`
- `docs/03_wit_and_manifest.md` §build-guests `--check` bullet: the same exit-`3` causes, and the `NON_GUEST_DIRS` roster. Check: `rg -q 'zero guests' docs/03_wit_and_manifest.md`
- `docs/21_data_defaults_and_fixtures.md` §1.1 Checker CLI contract: the zero-file refusal paragraph extends to "a file that cannot be parsed refuses to pass", naming `check-test-quality` as sharing the rule. Check: `rg -q 'cannot be parsed' docs/21_data_defaults_and_fixtures.md`
- `docs/15_config_keys_reference.md` §Deviations from OrcaSlicer (generated): gains the sentence "If `docs/ORCA_CONFIG_REFERENCE.md` is missing or parses to zero key rows, `cargo xtask gen-config-docs --check` exits 2 instead of rendering the no-deviation line `_No numeric default deviates from the OrcaSlicer reference._`." The sentence goes in the hand-written prose between the section heading and the `<!-- BEGIN GENERATED: orca-deviations ... -->` marker, never inside the marker pair: `splice` overwrites the block body, so prose inside it would make `cargo xtask gen-config-docs --check` exit `1`. Check: `rg -q 'parses to zero key rows' docs/15_config_keys_reference.md`
- `docs/adr/0014-xtask-guest-discovery-via-validated-filesystem-walk.md`: append an Amendment recording that skip lines are fatal for guest-claiming manifests and informational only for `NON_GUEST_DIRS`, quoting `witness` as the one sanctioned non-guest and the 27-of-44 measurement that rejected a sentinel-derived rule. Check: `rg -q 'rust-audit-remediation_01_ci-gate-fail-closed' docs/adr/0014-*.md`
- `docs/adr/0065-test-quality-gate-with-delayed-enforce-mode.md`: append an Amendment recording the second carve-out from its Decision's "report mode … exits 0" — a file that cannot be parsed refuses to pass in report mode too, as the pre-existing zero-file guard already did for a scan that saw nothing. Do not rewrite the Decision text; record the refinement, as the `Implemented` section already re-records the `TEST_QUALITY_ENFORCED` promotion without editing the Decision. Check: `rg -q 'cannot be parsed' docs/adr/0065-*.md`

`CLAUDE.md` is regenerated by `cargo xtask sync-agents`, never hand-edited (`.gitignore` line 52). It is not a committed doc.

## Open questions

None. Two authoring-time facts were measured rather than assumed: the single skip on a clean tree (`crates/slicer-wasm-host/test-guests/witness`, AC-3/AC-N4) and the 27-of-44 test-guest sentinel count that rejects the sentinel-derived classification (D2). Both are pinned by tests, not by prose.

## Deviations

Recorded by the swarm planner's pre-dispatch sanity check (implement mode) against the live tree. None changes scope.

- **PD-1 (AC-7 test roster).** AC-7 named `refuses_to_pass_when_enforced_scan_is_empty` as if both AST gates carried it. Only `xtask/src/check_literals.rs` does; `xtask/src/check_test_quality.rs`'s zero-file self-test is `refuses_to_pass_when_enforced_scan_is_empty_even_in_report_mode`. AC-7 now lists the per-module names. Its verify filter `refuses_to_pass_when` already matched both, so the command is unchanged.
- **PD-2 (AC-N1 line-number convention).** D7, AC-N1 and Step 9 said "first line of the block is line 1", which admits two readings (the opening `---`, or the first key line) and so two different expected numbers for the same fixture. Pinned to file line numbers with the opening `---` as line 1 — the convention `lint_canonical_home`'s harness-marker arm already uses (`line_no + 1`) — so `<path>:<line>` is a real file coordinate and AC-N1's expected number is unambiguous.
- **PD-3 (doc 15 edit placement).** The Docs impact bullet for `docs/15_config_keys_reference.md` did not say where the new sentence goes. Inside the `orca-deviations` BEGIN/END marker pair it would be overwritten by `gen_config_docs::splice` and turn `cargo xtask gen-config-docs --check` red; the bullet now places it in the hand-written prose above the BEGIN marker.
- **PD-4 (default rebuild path gains the fatal-skip refusal).** The Out bullet originally said "`build-guests` (the rebuild path) keeps printing skips to stderr and does not gain a new failure." D3.1 forwards `skips` through `check_command_in` → `check_command_core` → `check_command_core_for_mode`, and `build_command` calls `check_command_in`, so the default (no `--force`) rebuild path now aborts with `EXIT_INFRA_ERROR` (3) in `build_command_with` on a fatal discovery skip or zero guests instead of silently rebuilding from an incomplete guest set. The fail-closed behaviour is intended; the Out bullet is amended to state it, `--force` still prints classified skips to stderr without a new failure, and `build_command_refuses_a_fatal_discovery_skip` pins the default-path exit 3 before any rebuild.
- **Pre-existing out-of-scope failure (recorded at review iteration 2).** `cargo xtask check-deviations --check` exits `2` on `docs/DEVIATION_LOG.md:22: duplicate deviation ID 'DEV-209'`. Both `DEV-209` rows already exist at the packet base commit, and neither `docs/DEVIATION_LOG.md` nor `xtask/src/check_deviations.rs` is touched by this packet. The real-tree proof this verify line exists for is `cargo xtask gen-config-docs --check`, which exits `0` when run directly; the duplicate is left for a separate ledger cleanup.

Verified unchanged during the same check (no edit needed): all ten `discover_guests` call sites and the eleven `skips.push` sites in `xtask/src/build_guests.rs::discover_guests`; the 44-guest / 27-without-`[workspace]` test-guest measurement and `witness` as the single non-guest manifest; `check_command_core`'s seven parameters; the three `check_literals` and eight `check_test_quality` `run(..)` test call sites; the three `lint_canonical_home` test call sites; `.gitignore`'s `/CLAUDE.md` entry; and every census row MR-002, MR-003, MR-005, MR-006, MR-013, MR-015, MR-017 re-read against the cited symbol (all CONFIRMED on live code).
