# Data Defaults and Fixtures

**When to read this:** when you are writing or editing test code that constructs
struct literals, or when `cargo xtask check-literals` flags a violation. This is
a test-code conventions page, not a normative architecture doc.

Keywords: struct literal, exhaustive, FRU, functional record update, `..Default::default()`, waiver, watchlist, `check-literals`, `needless_update`, fixtures, `test_support`

---

## 1. The rule

In **test code**, a struct literal of a **watched type** must contain a `..`
rest (any base: `Default::default()`, a fixture call) **OR** an inline waiver
comment with a mandatory reason.

### 1.1. Checker CLI contract

Run `cargo xtask check-literals [--report] [PATH...]`. Positional paths use
component-aware workspace-relative prefix matching, so a path matches itself
or descendants but not a similarly named component. Output is sorted by
workspace-relative path and line, with forward-slash separators. Each
violation is printed as
`<ws-relative-path>:<line>: exhaustive literal of watched type \`<Name>\``;
the final summary is
`check-literals: <N> violation(s) in <M> file(s) (watchlist: <K> types)`.
Exit code 0 means no violations (and is also used by `--report`), 1 means
violations in enforce mode, and 2 means invalid usage such as an unknown flag.

A scan that collects zero enforced files refuses to pass (exit 1, distinct
error naming the workspace root), in every mode and with or without path
filters: a zero-file scan proves nothing, and it was the exact signature of a
stale cached xtask binary resolving a foreign checkout's dead root
(perf-vs-orca tickets 71/70 — "0 violations / watchlist: 0 types" while the
real watchlist was 159). The workspace root is resolved at runtime by walking
up from the current directory for a directory holding both `Cargo.toml` and
`crates/`, never from the binary's compile-time path. A file that cannot be parsed refuses to pass the same way: the scan would see fewer findings than exist, so `check-literals` and `check-test-quality` emit a `cannot parse` error naming the file and exit 1, including under `--report` (report mode downgrades findings, never a scan that could not read its input).

```rust
// OK — functional record update from Default
let p = Point3WithWidth { x: 1.0, y: 2.0, z: 3.0, ..Default::default() };

// OK — fixture base
let p = test_support::point3_with_width(1.0, 2.0, 3.0);

// OK — waived (reason mandatory)
let p = Point3WithWidth { x: 1.0, y: 2.0, z: 3.0, width: 0.0 }; // exhaustive: width is intentionally explicit here
```

An exhaustive literal (all fields spelled, no `..`) of a watched type in test
code is a violation. `cargo xtask check-literals` enforces this and exits 1 on
any violation; `--report` prints the same output and always exits 0. The gate is
**enforced since packet 199**, runs as the `check-literals preflight` in
`cargo xtask test`, and is required before committing.

Operationally, `cargo xtask test` performs the workspace-wide enforce scan
before the guest-freshness check. `cargo xtask test --summary-from` remains
gate-free because it only summarizes an existing test log.

## 2. Production-exemption rationale

The rule applies to **test code only**. Production `src/` literals stay
exhaustive on purpose.

Commit `a579fc18` (packet 193) is the canonical example: `Point3WithWidth`
gained a field, sweeping 165 files — ~90% one-line `overhang_distance_mm: None`
filler in test files. But the production sites (`slicer-wasm-host/src/marshal/*`,
`interpolate_point`, perimeter producers) received *real logic* for the new
field, not filler. Exhaustive literals there are compiler-enforced propagation
checkpoints; FRU there would have silently dropped `overhang_distance_mm` at the
WIT boundary. Production exhaustiveness is a feature, not churn.

Measured scale for context: `a579fc18` touched 165 files; re-derived 2026-08-07,
103 test files still construct `Point3WithWidth` literals.

## 3. Watchlist derivation

The watchlist is derived at run time — there is no manual ledger to keep in
sync. A type is watched when **all** of the following hold:

- it is a `pub` struct (tuple structs excluded; `pub(crate)` and narrower excluded);
- it has **≥ 5 named fields**;
- it is defined under `crates/*/src/**` (including structs in inline mods).

Enum struct-variants cannot fire: the watchlist derives from struct definitions
only, so a variant like `SomeEnum::PrintEntity { … }` is not a watched literal
by itself.

## 4. Waiver format

Use `// exhaustive: <reason>` when a literal must stay exhaustive. The reason is
mandatory (non-empty). Placement:

- on the same line as the literal's opening line, or
- on the line immediately above the literal.

```rust
let p = Point3WithWidth { x: 1.0, y: 2.0, z: 3.0, width: 0.0 }; // exhaustive: width must be explicit here
```

```rust
// exhaustive: this site intentionally pins every field
let p = Point3WithWidth { x: 1.0, y: 2.0, z: 3.0, width: 0.0 };
```

## 5. Fixture policy

The designated home for shared IR fixture bases is `slicer_sdk::test_support`
(fixture bases authored by packet 195). Prefer a fixture call over spelling a
literal with `..Default::default()` when the type has no safe default or when
several fields are meaningful together. Host crates consuming it take a
`slicer-sdk` dev-dependency with `feature = "test"`.

The API provides `print_entity_base(role)`, `wall_loop_base(loop_type,
boundary_type)`, and `ordered_entity_view_base(role)`. Their explicit enum
arguments avoid unsafe blanket `Default` implementations, and the returned
bases are intended for FRU composition.

For `property_testing` fixtures, use FRU over
`slicer_sdk::test_support::fixtures::print_entity_base` or an appropriate
`Default`, overriding the fields relevant to the property. Shared strategies
and oracles belong in `slicer_sdk::test_support::property_testing`; an oracle
must be independent of the production function under test. A durable
**concrete regression** is a named test using the concrete input in the owning
crate's ordinary test target. Seeds are diagnostics, never committed regression
history.

`regression::format_regression_fixture` turns a concrete failing input into a
readable Rust fixture statement block binding `input` (floats via `from_bits`, so
signed zero, infinities and NaN payloads survive; graph tuples, layers, geometry
and indexed meshes as literals). It is a starting point, not a test: the owning
crate must add an independently justified assertion against the real SUT and name
the root cause. Emitted layer fixtures use `print_entity_base` FRU for a
default `RegionKey` and pin `RegionKey`, `ExtrusionPath3D`, `Point3WithWidth` and
`TravelMove` field-for-field (with an `// exhaustive:` waiver) whenever a
non-default value must be preserved; regenerate them when those watched shapes
change. A layer carrying a side table the formatter cannot represent is rejected
rather than silently truncated.

`SliceRunOptions::default()` is the quiet test baseline. It uses
`MeshIR::default()` for the current schema version, leaves paths and options
empty or `None`, and intentionally keeps `progress_events = false` rather
than using the CLI default.

Scripted SCAD fixtures follow the same separation with one extra stage:

- The **scripted source** is evidence, not a fixture. `emit_scad` output plus the
  attempt journal under
  `target/property-testing/<run_token>/<property_id>/attempts/` records what was
  actually rendered (`recipe.json`, `recipe-bounds.json`, `source.scad`,
  `options.json`, `engine.json`, `state.json` before evaluation, then the
  evaluated `geometry.json` / `diagnostics.json` / `output.json`). It stays
  target-local and is never committed as an ad-hoc JSON blob.
- The **durable regression** is still a named owner test. A retained case is
  converted through `regression::format_regression_fixture` — contours as
  `ConcreteInput::Geometry`, meshes as `ConcreteInput::Mesh` — and the owning
  crate adds its own assertion. Seeds are diagnostics here too; a retained case
  directory is not regression history.
- `RecipeBounds` has a documented bounded `Default` for FRU composition, but live
  profiles must pass their measured bounds explicitly. `ScriptedCase` has **no**
  default: an exhaustive literal in a test carries an `// exhaustive:` waiver
  naming the complete replay-record contract, so adding a field fails the round
  trip instead of silently dropping it.

## 6. `clippy::needless_update` guidance

When converting a site, **omit default-equal fields** rather than spelling all
fields plus `..Default::default()`. Never write spell-all-fields + FRU — that
both trips `clippy::needless_update` and defeats the point of the rest.

```rust
// Prefer: only the fields that differ from the default
let p = Point3WithWidth { x: 1.0, ..Default::default() };

// Avoid: spelling every field then adding a rest
let p = Point3WithWidth { x: 1.0, y: 0.0, z: 0.0, width: 0.0, ..Default::default() };
```

## 7. Known blind spots

The scanner is syn-based and cannot see through everything. Known gaps:

### 7.1. Scanner scope

The enforced scan covers `crates/*/tests/**`,
`modules/core-modules/*/tests/**`, `crates/*/benches/**`, and inline
`#[cfg(test)]` subtrees in `crates/*/src/**`. The rule is item-level: any item
inside `crates/*/src/**` gated by `#[cfg(test)]` or `#[cfg(all(test, …))]` is
test scope, including non-module items such as free functions and `impl`
blocks and associated functions inside a test-gated `impl`. Conversely,
`#[cfg(any(test, …))]`, `#[cfg(not(test))]` and `cfg_attr(test, …)` stay
production and exempt, as recorded in §7 item 4 (the
`#[cfg(any(test, feature = "test"))]` entry under `## 7. Known blind spots`).
The tree `crates/slicer-wasm-host/test-guests/*/src` is intentionally exempt so
its WIT adapter shims remain compiler-enforced.

An out-of-line `#[cfg(test)]` module declaration is not followed into its
separately declared module file; only inline `#[cfg(test)]` and
`#[cfg(all(test, …))]` subtrees are scanned. In particular,
`modules/core-modules/*/src/property_tests.rs` files (such as the
classic-perimeter and fuzzy-skin property modules) are outside the scanner and
require the manual FRU/waiver review recorded in their evidence. A green
`check-literals` run is not evidence for those files.

`modules/core-modules/*/src/**` and `xtask/src/**` are not scan roots at all.
`cargo xtask check-test-quality` does not use the same roots:
`xtask/src/check_test_quality.rs::collect_enforced_files` scans
`crates/*/{tests,benches,src}/**` whole, every `modules/core-modules/*/**`
directory, and `xtask/src/**` (matching `AGENTS.md` §Test-quality gate), while
`check-literals` scans neither `modules/core-modules/*/src/**` nor
`xtask/src/**`. Out-of-line crate-source test files such as
`crates/slicer-runtime/src/region_partition/property_tests.rs` are also unread.
The per-site manual FRU/waiver review for the property-test blind spots is
recorded in `docs/testing/proptest-rollout-evidence.md` § 10.

1. **Macro range expressions.** A macro token tree with a top-level range
   expression (`field: 0..2`) reads the `..` as an FRU rest, suppressing
   detection (locked by test `scan_macro_range_blind_spot_documented`).
2. **Macro-generated struct definitions** are invisible to the watchlist. For
   example, `ResolvedConfig` in `crates/slicer-ir/src/resolved_config.rs` is
   emitted by a macro and is constructed with literals in ≥ 8 test files.
3. **Enum struct-variant name collisions.** `SomeEnum::PrintEntity { … }` would
   fire if the variant name collides with a watched struct name. No such
   collision exists today; the waiver is the escape hatch.
4. **`#[cfg(any(test, feature = "test"))]` mods** are treated as production
   `src/` and therefore exempt — e.g. `slicer_sdk`'s `test_support` declaration.
