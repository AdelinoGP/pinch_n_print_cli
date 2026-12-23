# ADR-0014 — `xtask` Guest Discovery Uses a Validated Filesystem Walk, Not `cargo_metadata`

## Status

Accepted (Packet 70 / TASK-216-guest-builder).

## Context

`cargo xtask build-guests` builds every guest WASM artefact in the workspace (core-modules + test-guests). It needs to discover the guests, check their freshness against tracked sources, and rebuild stale ones. The obvious approach — read `cargo_metadata` to enumerate workspace members — does not work in this repository.

Each guest `Cargo.toml` declares its own `[workspace]` sentinel so that the parent workspace's `cargo` invocations do not accidentally pull guest deps into the host build graph. The sentinel is load-bearing: removing it would re-introduce `wit-bindgen` and friends into the parent `Cargo.lock`. The side-effect is that `cargo metadata` from the parent workspace reports zero guest members; the guests are invisible to it.

Additionally, the xtask is invoked from the agentic build hook. Hook latency matters: anything pulling `wasmtime`, `slicer-runtime`, or `pyo3` into the xtask compile graph adds seconds to every cold rebuild. The xtask must stay lean.

## Decision

**Guest discovery is a validated filesystem walk over two tree-roots, with no `cargo_metadata` involvement.** Concretely:

- `xtask/src/build_guests.rs` walks `modules/core-modules/*/wit-guest/` and `crates/slicer-wasm-host/test-guests/*/` using `walkdir`.
- For each candidate `Cargo.toml`, the discoverer parses it via `toml` and validates a per-tree shape predicate:
  - **Core-modules wit-guests:** `[lib].crate-type = ["cdylib"]` + `[workspace]` sentinel + path-dep on the parent core-module crate.
  - **Test-guests:** `[lib].crate-type = ["cdylib"]` + `[workspace]` sentinel + dep on `wit-bindgen`.
- Candidates that fail validation surface as `SKIP:` lines (informational, not fatal) so authors learn early when a guest stops matching the contract.
- Artefact output paths are per-tree conventions, stable across the packet lifetime:
  - core-modules: `modules/core-modules/<dir>/<dir>.wasm`
  - test-guests:  `crates/slicer-wasm-host/test-guests/<crate-name>.component.wasm`
- [Historical] Freshness was originally computed from an artefact-mtime list of WIT and shared crate paths; the current rule is the packet-231 per-guest dependency closure and artifact-verified WIT check recorded in the amendment below.
- The xtask crate's `Cargo.toml` declares only `walkdir` and `toml` as deps. It MUST NOT depend on `slicer-runtime`, `slicer-wasm-host`, `wasmtime`, `pyo3`, `truck-stepio`, or `meshopt`.

## Consequences

- **Discovery works correctly with the `[workspace]` sentinel pattern.** The pattern stays in place; the xtask sees the guests; nothing leaks into the parent build graph.
- **Hook latency stays low.** Cold xtask builds finish in single digits of seconds.
- **Freshness is precise without being conservative (revised — see Amendment — 2026-08-20 (packet 231)).** [Historical: touching `slicer-core` did not trigger a guest rebuild storm under the `shared_crates` model; touching the WIT files did — retained as record, superseded by per-guest dependency closure and artifact-verified WIT freshness.]
- **Layout changes require xtask updates.** Moving the test-guests directory or renaming a tree-root requires editing `build_guests.rs`. This is a deliberate trade — `cargo_metadata` would be more flexible but unusable.
- **A path drift exists between the original packet 70 spec and the on-disk layout.** The packet spec referenced a top-level `test-guests/` tree-root that was never materialised; the actual location is `crates/slicer-wasm-host/test-guests/`. The discrepancy was resolved 2026-06-17 (see git history); the on-disk layout is authoritative.

## Rejected alternatives

- **Use `cargo_metadata`.** Returns zero guests because of the `[workspace]` sentinel. Removing the sentinel would pull `wit-bindgen` into the host build graph. Rejected.
- **Drop the `[workspace]` sentinel and accept the dep-leak cost.** The cost is large (cold host rebuilds get materially slower; wit-bindgen ABI churn becomes a host-build risk). Rejected.
- **Hard-code the guest list in `build_guests.rs`.** Authors adding a new guest would have to remember to register it; mistakes would surface as silent skip. Rejected in favour of automatic discovery with validation feedback.

## Future reviewers

- Do not add `slicer-runtime`, `slicer-wasm-host`, `wasmtime`, or any heavy crate as an `xtask` dep. Verify with `cargo tree -p xtask --edges normal`.
- Do not migrate discovery back to `cargo_metadata` without first removing the `[workspace]` sentinels and measuring the impact on host build times.
- If a new tree-root is added for a third class of guest (e.g. example modules), add a new shape predicate alongside the existing two — do not relax the existing ones.

## Amendments

### Guest freshness amendment (2026-08-01)

The original stale freshness exclusion was: "`slicer-core` and `slicer-helpers` are explicitly NOT tracked (the former is optional per guest; the latter is host-only)."
Packet 185's current freshness rule tracks `slicer-core` as a universal guest
dependency in `xtask/src/build_guests.rs::shared_crates` (since 2026-07-25).
Packet 185 edits `slicer-core` and requires `cargo xtask build-guests --check`
to catch stale guests. Reference: the corresponding deviation-log amendment row.

### Amendment — 2026-08-20 (packet 231): dependency closure replaces shared_crates

Packet 231 retired the hardcoded `shared_crates` list and replaced it with a
per-guest dependency closure walk, and moved WIT freshness from file-mtime
fingerprinting to artifact verification (see packets 229/230). Under the new
model a guest is stale only when its dependency closure (including `slicer-core`
only when the guest's manifest actually path-depends on it) is out of date or
its embedded WIT world — established by decoding the artifact and comparing
package-qualified declarations against canonical — disagrees; WIT staleness no
longer rebuilds all guests. The Consequences claim that touching `slicer-core`
avoids a rebuild storm is superseded. The `shared_crates` / mtime language is
retained as historical record.

The closure walks path dependencies from normal, target-specific, and
build-dependency tables, includes optional path dependencies, excludes
dev-dependencies, and canonicalizes and deduplicates manifests with cycle
protection.

### Amendment — fail-closed discovery (rust-audit-remediation_01_ci-gate-fail-closed)

The Decision's "Candidates that fail validation surface as `SKIP:` lines (informational, not fatal)" is refined: skip lines are informational only for directories on the `NON_GUEST_DIRS` roster in `xtask/src/build_guests.rs`. The single sanctioned non-guest is `crates/slicer-wasm-host/test-guests/witness` — a root-workspace helper crate (rlib, no `cdylib`, no `wit-bindgen`) colocated under the test-guest root, not a guest. A manifest under a guest walk root that fails its shape predicate is a fatal discovery skip: the directory's presence there is the claim that a guest lives there, so the guest set is incomplete and every consumer refuses before planning from it. `build_guests::fatal_skip_error` is the one message builder; `build-guests --check` maps any fatal skip to `EXIT_INFRA_ERROR` (exit 3), and `build-guests --sync-locks`, `dist` and `editions` refuse at their own gates. A zero-guest discovery is likewise `EXIT_INFRA_ERROR`, not fresh.

A sentinel-derived rule was measured and rejected: 27 of the 44 discovered test guests carry no `[workspace]` sentinel, so treating a sentinel-less guest as informational would silently downgrade a majority of real guests. Deriving the exemption from `[lib].crate-type` would likewise hide a real guest that lost `cdylib` — which is exactly what the one non-guest looks like. The Decision text is left as written.
