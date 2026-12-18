# AGENTS.md

`docs/` is the canonical source for architecture, IR schemas, WIT contracts, scheduler behavior, and the coordinate system. **Read the relevant doc before answering architecture questions or modifying contracts** — do not rely on summaries here. For the full doc index with one-line descriptions of each file, read `.agents/doc-index.md`.

For pipeline geometry diagnosis, read `docs/19_visual_debug.md` alongside
`docs/17_agent_debugging.md`; the former defines visual-debug bundles and the
latter defines timing, DAG, and manifest diagnosis.

## Workflow

- For complex issues, verify the root cause and plan the proper implementation before editing code, rather than applying quick band-aid fixes.

## Build & Test Commands

```bash
cargo build --workspace
cargo clippy --workspace --all-targets -- -D warnings  # required before committing
cargo xtask check-literals                              # required before committing
cargo xtask check-fmt                                   # required before committing; Windows-safe formatting gate
cargo test -p slicer-scheduler --test scheduler_contract core_module_ir_access_contract_tdd   # narrow run; slicer-runtime's buckets are unit|contract|executor|integration|e2e
cargo xtask build-guests                             # build all guest WASMs (core-modules + test-guests; needs wasm32 target)
cargo xtask dist --edition <developer|hybrid|integrated> # build guests + pnp_cli (release), stage into target/dist/<edition>/ (add --debug for debug binary)
cargo run --bin pnp_cli --release -- slice --input model.stl --output model.gcode
```

**Use `cargo xtask check-fmt`, not `cargo fmt --all`.** The aggregate form puts every
workspace file on one rustfmt command line (~1,200 files here), which exceeds the
Windows `CreateProcess` limit and fails with `The filename or extension is too long.
(os error 206)` before rustfmt runs. `check-fmt` runs `cargo fmt -p <package> -- --check`
once per workspace member — the same packages `cargo fmt --all` covers — and reports
which packages need formatting; `cargo xtask fmt` applies the fixes. CI runs the same
command, so both platforms gate identically.

Benchmark commands and the HTML slicer report (`--report`) are rarely needed — read `.agents/aux-commands.md` when you need them.

## Post-Merge Naming (Packet 69)

- `slicer-host` library → `slicer-runtime` (crate name)
- `slicer-cli` crate → deleted (verbs absorbed into `pnp_cli`)
- `slicer` / `slicer-host` binaries → `pnp_cli`

## Community Modules

Real community modules are authored in forks as pinned submodules and are never added to this repository. The committed dragon-curve module is a labeled example only, not a community module shipped from this repository. See `docs/14_submodule_programming_languages.md` and `docs/specs/_OLD/community-modules-dragon-curve-infill.md` for the programming and example details.

## Test Discipline

**Canonical parity correctness is the highest priority.** Leave self-captured-baseline tests red if needed; never weaken the canonical implementation to make them pass. Do not defer parity-audit findings with inconsistent or fabricated justifications — verify canonical equivalents thoroughly before claiming absence, and update test fixtures to match canonical-correct output when the canonical fix changes behaviour.

**Do not run `cargo test --workspace` by default.** The full suite is >1000 tests, ≥11 minutes. Default to the narrowest test that proves the change:
- A single test:        `cargo test -p <crate> --test <file> -- <test_name> --nocapture`
- One test file:        `cargo test -p <crate> --test <file>`
- One crate:            `cargo test -p <crate>`
- Type-check only:      `cargo check --workspace --all-targets`

**Always use `--all-targets` for check/clippy gates.** Plain `cargo check/clippy --workspace` does **not** compile test/bench targets — a change can leave test targets non-compiling while the gate stays green. The acceptance gate must build all targets.

### Feature-gated test files report green when they don't compile (MUST follow)

**A narrow `-p <crate>` run does not enable that crate's non-default features. Test files gated on one silently compile to *zero tests* and the run prints `ok`.** This is worse than a normal false negative: there is no skip notice, no "0 filtered out" oddity in the aggregate, just a clean green wall.

Two mechanisms do this, and `slicer-core` uses both: 11 test targets carry `required-features = ["host-algos"]` in `Cargo.toml` (Cargo skips building them outright), and most of `crates/slicer-core/tests/arachne_*.rs` additionally open with `#![cfg(feature = "host-algos")]` (the file compiles to an empty binary). With `default = []`, a bare `-p slicer-core` run gets neither.

Under `--workspace` the feature is unified on: `slicer-runtime`, non-wasm `slicer-sdk`, and `slicer-wasm-host` each depend on `slicer-core` with `features = ["host-algos"]`. `slicer-gcode` has no production `slicer-core` dependency; its packet-196 dev-dependency on `slicer-sdk` with feature `test` pulls `slicer-core/host-algos` into the slicer-gcode DEV graph only. For `slicer-sdk`, the self dev-dependency enables the feature, so bare runs work; `cargo test -p slicer-sdk --features test` remains the explicit belt-and-braces invocation.

```bash
cargo test -p slicer-core --features host-algos --no-fail-fast   # correct
cargo test -p slicer-core                                        # arachne suite silently absent
```

**Measured, 2026-07-27.** A six-commit arachne parity series was verified with the bare command at every step and reported "64/64 binaries green" throughout. The correct invocation showed **74** binaries and four failures — one of them a regression introduced three commits earlier (a closed-polygon change that collapsed two vertices of the local-maxima micro-loop). It surfaced only because `cargo test --workspace` enables the feature transitively via another member, so the *broad* run disagreed with every narrow run that preceded it.

Rules:
- Before trusting a narrow run, check the crate's `[features]`, its targets' `required-features`, and grep the test files for `#![cfg(feature`.
- **A binary-count drop between a narrow run and a `--workspace` run means the narrow run was blind — never the reverse.** Reconcile the counts before concluding anything.
- Never explain away a failure that appears only under `--workspace` as a feature-unification quirk without first confirming the narrow run actually compiled the tests.

`cargo test --workspace` is permitted **only** when:
1. The user explicitly asks for it, OR
2. A packet's acceptance ceremony / completion gate (`packet.spec.md` / `implementation-plan.md`) requires it for closure, AND every narrower verification command on that packet has already passed.

When a packet does require it, dispatch it to a sub-agent with a `FACT pass/fail` return — never absorb the full output. See `.agents/skills/swarm/SKILL.md` and `.agents/skills/spec-review/SKILL.md`.

### `cargo xtask test` — the gated entry point

`cargo xtask test [ARGS...]` runs the `check-literals preflight`, then `cargo xtask build-guests --check` (rebuilding if any guest is stale), then execs `cargo test ARGS...` with output tee'd to `target/test-output.log`. It is the **enforced entry point** for any test run that touches guest WASM artifacts — i.e. the two `cargo test --workspace` cases above and any whole-suite / multi-crate run.

`cargo xtask test --summary [ARGS...]` — same pipeline but prints a compact LLM-friendly digest (one `test result:` line per test binary, failing-test detail, final `PASS`/`FAIL`, full-output path). **Prefer `--summary` for agent-driven runs.**

`cargo xtask test --summary-from <FILE>` (or `-` for `target/test-output.log`) — re-summarizes an existing log without re-running tests. Its exit code follows the log's own verdict: `0` when the log is green (`VERDICT: PASS`), `1` when it is red (`VERDICT: FAIL`), and `2` when the file is missing. A log with no `test result:` line is never green.

**Rule:** before running `cargo test --workspace` (or any broad test run after stashing working-tree changes to diagnose a regression), you MUST use `cargo xtask test --workspace`. This guarantees the guest-WASM freshness gate fires. A stale guest is your bug until `--check` proves otherwise (see "Guest WASM Staleness" below). Narrow runs stay on plain `cargo test`.

**Regression-diagnosis workflow (enforced):** when you stash working-tree changes to bisect / diagnose a regression (per the `diagnosing-bugs` skill), the test run after stashing MUST go through `cargo xtask test` so the freshness gate runs against the stashed (baseline) tree, not whatever guest artifacts happen to be on disk. Skipping the gate during a bisect silently attributes stale-guest failures to your stashed code.

### Test output must always tee to `target/test-output.log`

The Bash tool truncates long console output. **Every `cargo test` / `cargo nextest` invocation MUST redirect combined output to `target/test-output.log`:**

```bash
mkdir -p target && cargo test -p <crate> --test <file> 2>&1 | tee target/test-output.log
```

(PowerShell: `cargo test ... 2>&1 | Tee-Object -FilePath target/test-output.log`.)

When inspecting results, you MUST read the file — never re-run the tests to see more output:
- Summary lines: `Grep` for `^test result` in `target/test-output.log`.
- Failures: `Grep` for `FAILED|panicked at|---- .* stdout ----` with `-C 5`.
- Specific test: `Grep` for the test name, then `Read` the surrounding lines.

**Prohibited:** re-invoking `cargo test` because the previous run's stdout was truncated, claimed to "only show doc-tests", or "needs the full picture". The full picture is already on disk — read it. Capture findings before launching the next run (the log is overwritten each run).

### Struct-literal churn gate (MUST follow)

In test code, a struct literal of a watched type (a `pub` struct with ≥5 named fields defined under `crates/*/src`) must use a `..` rest (FRU) or an `// exhaustive: <reason>` waiver. Production `src/` literals stay exhaustive. Full rule, watchlist derivation, and waiver format: `docs/21_data_defaults_and_fixtures.md`.

`cargo xtask check-literals` enforces this (exit 1 on violations); `--report` mode lists violations and exits 0. This gate is **enforced since packet 199**, is required before committing, and runs as the `cargo xtask test` `check-literals preflight`.

### Test-quality gate and authoring standard (MUST follow)

Test code is also governed by `docs/22_test_quality.md`: a test may only claim what it can falsify. The recurring false-green patterns (self-referential oracle, success-only assertion, vacuous loop, hand-maintained roster, source-grep assertion, silent fixture skip, scaffolding self-assertion, decorative assert) are listed in `docs/22_test_quality.md`; the mechanically detectable subset is enforced by `cargo xtask check-test-quality` (R1/R3/R6/R8 implemented; R2/R4/R5/R7 stay review-guided per `docs/22_test_quality.md` §5; R1 also flags `assert_eq!`/`debug_assert_eq!` of one plain path; waiver `// test-quality: <reason>` naming the protected surface/contract/gate). Retire-if-unjustified is the standard for existing tests (ADR-0064). The gate is **enforce mode** since the test-quality remediation program's final wave (row #28, ADR-0065): before committing, run `cargo xtask check-test-quality` (exit 1 on unwaived findings; `--report` lists them without failing). Its scan covers crate `tests/`, `benches/` and `src/`, `modules/core-modules/**` and `xtask/src/**`; `vendor/**` and `crates/*/test-guests/**` are outside.

### Property tests (Proptest/OpenRSCAD)

Run property tests through the registry lane: `cargo xtask test --summary --properties --tier routine` (`--with-scad` adds the SCAD records; `--seed <u64>` replays a retained seed). The owner features `property_testing` / `property_testing_scad` are default-off, so a bare `cargo test -p <crate>` compiles the properties out.
The runner's census fails any missing, ignored or unregistered `proptest_*` test (`missing_property_execution`, `unregistered_property_test`); a green zero-test lane is never acceptance.
Registry: `test-properties.toml`. Charters, profiles, replay and failure artifacts: `docs/testing/properties.md`. Windows PR lanes and the manual `properties-extended-windows` dispatch: `.github/workflows/ci.yml`. Rollout status and open gates: `docs/testing/proptest-rollout-evidence.md`.

## Coordinate System Hazard

**1 unit = 100 nm (10⁻⁴ mm)**, NOT 1 nm like OrcaSlicer. Divide OrcaSlicer constants by 100. Use `Point2::from_mm(x, y)` / `mm_to_units()`. `slicer_ir::UNITS_PER_MM` is the sole millimetre-factor definition and `slicer_ir::mm_to_units_truncating` is the named canonical-truncation variant (only where the ported canonical code truncates) — never reach for a bare `10_000.0` or a hand-rolled conversion. Full porting checklist in `docs/08_coordinate_system.md`.

## Config Key Naming Convention

All config key strings in Rust code (host-side and module-side) must use **snake_case** (underscores), never kebab-case (hyphens).

- Correct: `config.get("apply_to_all")`, `ConfigKey::from("fuzzy_skin.apply_to_all")`
- Wrong:   `config.get("apply-to-all")`, `ConfigKey::from("fuzzy_skin.apply-to-all")`

Module manifest TOML section headers already use snake_case. Runtime key strings must match.

- `_mm` suffix is a PnP-provenance marker: it signals a PnP-invented dimensional key with no canonical OrcaSlicer counterpart. Do not strip it in a rename sweep. Current members (membership-by-rule, not a frozen list): `narrow_loop_length_threshold_mm`, `support_branch_merge_distance_mm`, `support_layer_height_mm`, `wave_overhang_anchor_depth_mm`. A future rename sweep must verify a canonical counterpart exists before stripping `_mm` — positive precedent: `support_top_z_distance_mm` → `support_top_z_distance` and `ironing_spacing_mm` → `ironing_spacing`; these four are the negative precedent.
- `mm3_per_mm` (e.g. `wave_overhang_flow_mm3_per_mm`) is not this marker: the suffix there spells the unit (mm³/mm). Also keep, different reason.

## Code Style

- **Never load large JSON fixture files (>1MB) directly.** Re-record via dedicated `record_*` test functions instead. (Confidence: 0.70)

## Guest WASM Staleness (MUST follow)

Guest `.wasm` artifacts under `modules/core-modules/*/` and `crates/slicer-wasm-host/test-guests/*.component.wasm` are **not** rebuilt by `cargo build` or `cargo test`. Stale guests fail typed instantiation at runtime and surface as test failures that look unrelated to your edits but are not. **All guests of both trees build into one shared target dir at `<ws_root>/target/guests`** (real layout `target/guests/wasm32-unknown-unknown/release/`; one `CARGO_TARGET_DIR`, not one `target/` per guest). Per-guest `[workspace]` sentinels are retained, so guests remain separate workspaces.

This is **Artifact-verified freshness** as defined in CONTEXT.md: `cargo xtask build-guests --check` decodes each existing artifact (`wasm-tools component wit`) and compares its embedded WIT world against the canonical WIT. The fingerprint covers code inputs only, derived per guest from its Cargo path-dependency closure (dependencies, target-specific dependencies, and build-dependencies via `Cargo.toml` walk; never `dev-dependencies`). Each `Cargo.toml` in that set is hashed **normalized** (`manifest_fingerprint_bytes` in `xtask/src/build_guests.rs`): comments, formatting, `[dev-dependencies]` (top-level and per-target) and `[[test]]`/`[[bench]]`/`[[example]]` targets are stripped, so a test-only manifest edit (e.g. a property packet adding a test target to `slicer-core`) does not mark guests stale, while feature, dependency and package edits still do; WIT staleness is answered by the artifact itself, not by fingerprinting WIT files.

**You MUST run the freshness check before attributing any guest, component, host-integration, or module-dispatch test failure to your changes, to "flaky tests", to "a separate workstream", or to "unrelated infrastructure":**

```bash
cargo xtask build-guests --check
```

The answer is an **exit code** — `0` (`EXIT_FRESH`) means every artifact is fresh, `1` (`EXIT_STALE`) means at least one guest is stale (one `STALE: <name>` line per stale guest), and `3` (`EXIT_INFRA_ERROR`) means the checker **could not form an opinion** — `wasm-tools` is missing, the canonical WIT set is unreadable/empty, zero guests were discovered, or a guest manifest failed the guest shape predicate during discovery (infrastructure error, not staleness; do not treat as clean). Do not grep for `STALE:` to decide freshness — an exit-`3` run prints no `STALE:` lines and would otherwise read as clean. If the check reports stale (exit `1`), rebuild (drop `--check`) and re-run the failing test before drawing any conclusion.

**Fatal discovery skips.** A manifest under a guest walk root that fails its shape predicate is a fatal discovery skip: `build-guests --check`, `build-guests --sync-locks`, `dist`, and `editions` all refuse to proceed (exit `3` for the freshness check; non-zero for the others) rather than planning from an incomplete guest set. Only directories listed in `NON_GUEST_DIRS` (`xtask/src/build_guests.rs`) are sanctioned non-guests and stay informational — today exactly one, `crates/slicer-wasm-host/test-guests/witness`. Do not derive the exemption from a manifest shape such as a missing `cdylib` or `[workspace]` sentinel: a broken guest looks identical, and 27 of the 44 discovered test guests carry no sentinel.

**In-tree vs fingerprint staleness.** The `build-guests --check` fingerprint covers code inputs only (never mtimes) and judges the shared-target artifacts under `target/guests/`. The integrated-parity harness (`crates/slicer-runtime/tests/common/integrated_parity_harness.rs::assert_guest_freshness`) judges the **in-tree** artifacts (`modules/core-modules/*/*.wasm`, gitignored) by mtime against the guest's own sources. The two checks can therefore disagree: `--check` exit `0` with a red `guest artifact is stale` panic means the staged in-tree copy is older than its sources — run `cargo xtask build-guests --force` (refreshes both the shared target and the staged in-tree copies) and re-run the test. Never "fix" this by touching sources to align mtimes.

`cargo xtask build-guests` consults that same check and **rebuilds only the stale guests**; a clean tree is a no-op. `--force` restores the old unconditional full rebuild of every discovered guest. An infrastructure error (exit `3`) aborts the build and never falls back to a full rebuild.

`--check` has a **second failure mode: lock convergence.** It reports guest lockfiles that resolve different versions of the same crate within the same semver-compatibility line, one deterministic line per diverging crate. Divergence is **staleness (exit `1`)**, never an infrastructure error. Intra-lock semver-major coexistence (one lock holding syn 1.x and 2.x) is not divergence. The remedy is `cargo xtask build-guests --sync-locks`, which regenerates every guest lockfile in one pass; it skips guests that are members of the root workspace (those without their own `[workspace]` sentinel), because `cargo generate-lockfile` there would clobber the ROOT `Cargo.lock` — those guests resolve against the root workspace lock and their own committed lockfiles are vestigial and excluded from divergence analysis. Note that the default `build-guests` rebuilds stale artifacts only; it does **not** fix lock divergence, so a diverging tree stays red under `--check` until `--sync-locks` runs.

**Prohibited claims unless `--check` was just run and returned clean (exit `0`):** "the wasm rebuild is a separate workstream", "this is unrelated to my changes", "the build scripts are out of scope for this packet", or any equivalent deflection. Treat a stale guest as your bug until `--check` proves otherwise (exit `0`).

**Accelerated mode uses a mode-distinct namespace.** Accelerated guest artifacts live under `target/guests-accelerated/`, not the ordinary `target/guests/`, with their own freshness fingerprints and policy/toolchain identity metadata. They are checked with `cargo xtask build-guests --accelerated --check`, and `cargo xtask build-guests --accelerated` rebuilds only the stale accelerated guests (consulting that same mode-aware check; `--force` remains the unconditional rebuild). Ordinary `cargo xtask build-guests --check` never validates opposite-mode artifacts: a clean ordinary artifact is not evidence that the accelerated artifact is fresh, and vice versa. See `docs/23_controlled_perimeter_builds.md` for the accelerated gate sequence.

## WIT/Type Changes Checklist

When modifying WIT types or interface definitions:
1. Search all `wit_host.rs`, `dispatch.rs`, and `wit_guest` modules for the affected type.
2. Verify type identity matches across component boundaries (e.g., `list<object-id>` in one file and `list<MeshObjectView>` in another causes linking failures).
3. Run `cargo build --tests` after WIT changes.
4. Edit the canonical source at `crates/slicer-schema/wit/` — both host (`bindgen! path:`) and guest macro (`include_str!`) read these files directly. There is no inline copy to keep in sync.

## Spec Packet Workflow

Implementation work is organized into spec packets under `docs/spec_packets/<prefix>_<NN>_<packet-name>/`. New packets contain `packet.spec.md` and `implementation-plan.md`; legacy packets keep their existing files. Use `/spec-packet-generator` to author, `/spec-review <packet> --preflight` for an optional independent preflight, and `/swarm <packet>` to implement and close. See `docs/spec_packets/README.md` for the lifecycle and implementation gotchas. Before closure, run `cargo build --workspace`, the packet's narrow verification commands, and `cargo clippy --workspace --all-targets -- -D warnings`; see Test Discipline above for workspace tests.

## In-Tree Citation Style (MUST follow)

**Cite in-tree code by symbol name. A line number is a navigation hint, never the identifier.**

- Correct: ``` `WORLD_LIFECYCLE_EXPORTS` (`crates/slicer-schema/src/lib.rs`) ```, ``` `is_stale`'s `newest_src > art` comparison ```, ``` the `#[export_name]` shim in `lifecycle_shim_tokens` ```
- Wrong: ``` `crates/slicer-schema/src/lib.rs:230` ``` as the sole identifier of a thing.

This applies to spec packets (`docs/spec_packets/**`), ADRs, `docs/`, and code comments — the same rule the section below imposes on OrcaSlicer citations, and for the same reason.

**Why:** measured, in this repo. A packet-162 preflight found **11+ of ~34 line ranges wrong while every symbol name resolved cleanly**. The pins had rotted *within a single session*, because they were captured from editor buffers of files that were dirty at the time. One (`delete lines 159-170`) named a closure that actually ends at `:171`; following it literally would have left a dangling `});` and a non-compiling file. An off-by-one pin looks exactly like a correct one, which is what makes this class dangerous rather than merely untidy.

**A symbol name is not enough on its own — give the crate-qualified path.** Same packet, same session: a brief said `loader.rs::path_object_id` without a crate. A downstream agent resolved it to `crates/slicer-runtime/src/loader.rs`, which does not exist (the real file is `crates/slicer-model-io/src/loader.rs`), and the fiction survived an authoring pass, a self-preflight, an independent review, and a 32-pin verification sweep — because every one of them checked whether the *line* was right and none asked whether the *file* existed. Bare basenames like `loader.rs`, `lib.rs`, and `main.rs` are ambiguous across a dozen crates here; always write the path from the workspace root.

If you write a line number, re-verify it against disk at the moment you write it, and make sure the surrounding prose names the symbol so the citation survives the pin going stale. When verifying someone else's citation, check that the path resolves *before* checking the line — a green line-check on a non-existent file is not possible, so if your sweep passed, confirm it was actually reading the file you think it was.

## Ledger Facts Must Be Re-derived, Not Quoted (MUST follow)

Distinguish two kinds of fact, because they rot differently:

- **Code facts** — a symbol's name, a function's shape, what a branch does. Verified once against the tree, they hold. Cite them freely.
- **Ledger facts** — the highest `DEV-###`, the next free packet number, a file's line count, a commit SHA, "N open deviations", "the active packet is X". These are **mutable shared state**, and they change *while you work* — often because you, a parallel agent, or a rebase changed them.

**Never freeze a ledger fact into an artifact that outlives the moment you read it.** Re-derive it at the point of use. Concretely: don't tell an agent that a deviation ID is free — tell it to run `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1` and take the next one. Don't write "(362 lines)"; write "long; ranged reads only". Don't pin a SHA you might amend.

**Why:** every stale-fact failure in the ADR-0045 queue was a ledger fact, never a code fact. A coordinator treated the next ID as free, another packet filed it first, and the packet it briefed duplicated a committed row. An ADR cited as "~227 lines" was 314 by the time it was read. A packet's "362 lines" rotted three times in ten minutes. A cited SHA was orphaned by an `--amend` minutes later. In each case the fact was *true when written* and false when used — which is exactly the failure a careful reader cannot catch, because nothing looks wrong.

## OrcaSlicer Attribution Rules

Any time an agent ports or translates C++ code from OrcaSlicer into this codebase, it MUST prepend the standard porting header defined in `docs/ORCASLICER_ATTRIBUTION.md` to the top of the new file. This ensures AGPLv3 compliance and proper attribution.

## OrcaSlicer Citation Style (MUST follow)

**Cite canonical OrcaSlicer code by file + function name. NEVER by line number.**

- Correct: ``canonical `generateJunctions` (`SkeletalTrapezoidation.cpp`)``, ```LimitedBeadingStrategy.cpp::compute`'s over-cap branch``
- Wrong: ``` `SkeletalTrapezoidation.cpp:1740-1744` ```, ``` `DistributedBeadingStrategy.cpp:132-144` ```

**Why:** OrcaSlicer is **not vendored in this repo and is not available to every developer.** A line number is pinned to whatever upstream revision its author happened to have open, so it silently drifts and becomes unverifiable — or actively wrong — for everyone else. A real example: `DistributedBeadingStrategy.cpp:132-144` was cited for `getOptimalBeadCount`; in another upstream revision that file is 100 lines long and the function sits at `:92-98`, so the citation pointed at nothing. There are ~129 line-pinned citations across ~22 C++ files in this tree; treat every one as unverified. Function names are stable across versions and greppable by anyone with any checkout.

Applies to code comments, ADRs, `docs/DEVIATION_LOG.md` rows, and spec packets. Prefer naming the function and describing the behaviour precisely enough to find it; if a range is genuinely needed, quote the code rather than cite coordinates.

Existing line-pinned citations are legacy. **Drop the line numbers on any citation you touch**; do NOT mass-rewrite the rest.

If you have a local OrcaSlicer checkout, use it to verify behaviour before claiming canonical says anything — but never cite its line numbers, and never assume a reviewer has it.
