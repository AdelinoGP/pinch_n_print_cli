# clipper2-rust 1.0.3 → 1.1.0 delta — upstream evidence

Date: 2026-09-22 · Ticket: `.scratch/perf-vs-orca/issues/16-clipper2-1-1-0-upstream-evidence.md`
Feeds: `.scratch/perf-vs-orca/issues/17-clipper2-cost-output-verdict.md` (measured A/B).

Scope: source-reading research only — no cargo builds or tests were run (ticket
rule). Symbols are cited by name throughout (repo discipline: never by line
number alone).

Placement note (research-skill convention): the repo has no pre-existing
committed research-notes directory (`tmp/` findings files are gitignored), so
this file lands at the ticket-prescribed `docs/research/clipper2-1-1-0-delta.md`.

## Sources (primary)

1. **Registry crate sources** (exact trees cargo built against):
   `%USERPROFILE%\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\clipper2-rust-1.0.3`
   and `…\clipper2-rust-1.1.0`. Compared in full with `git diff --no-index`,
   plus a per-file SHA-256 pass with newline normalization to separate real
   content deltas from CRLF/LF-only churn.
2. **`.cargo_vcs_info.json`** in each packaged crate: 1.0.3 was packaged from
   upstream commit `11a62c6802169f32b929b8694969307ac22d91f3`; 1.1.0 from
   `09e9505f99a18136505a64485011a292d4375a3a`.
3. **Upstream repository** — the `repository` field of the crate's own
   `Cargo.toml` (identical in both versions), recorded here rather than guessed:
   `https://github.com/larsbrubaker/clipper2-rust` (reachable, HTTP 200).
   - Compare of the two recorded SHAs:
     `https://github.com/larsbrubaker/clipper2-rust/compare/11a62c6802169f32b929b8694969307ac22d91f3...09e9505f99a18136505a64485011a292d4375a3a`
     — reports **10 commits, 7 files changed**, ending at the release commit
     `09e9505` "Release 1.1.0: PolyFace64 face extraction" (2026-07-22).
   - Tags: `https://github.com/larsbrubaker/clipper2-rust/tags` — `v1.1.0` →
     `09e9505f…` (Jul 23, 2026) and `v1.2.0` → `32519f102e0113119823b9649739f311613ca042`
     (Sep 18, 2026). **No v1.0.3 tag exists upstream**; 1.0.3 is identified by
     its `.cargo_vcs_info.json` SHA `11a62c6…`, which the compare accepts as
     the window base.
4. **This repo**: `docs/DEVIATION_LOG.md` (DEV-173 and DEV-166 rows),
   `crates/slicer-core/src/polygon_ops.rs` (call-site mapping),
   `crates/slicer-core/src/arachne/preprocess.rs` (call sites).

## The complete 1.0.3 → 1.1.0 delta (packaged sources)

Per-file comparison of the two registry trees:

| File | Delta |
| --- | --- |
| `src/clipper.rs` | **CONTENT-DIFF** — +58 lines, pure additions |
| `src/clipper_tests.rs` | **CONTENT-DIFF** — +47 lines, two new tests |
| `README.md` | CONTENT-DIFF — docs only (new API blurb, support section, test count 444 → 456) |
| `Cargo.toml` / `Cargo.toml.orig` | CONTENT-DIFF — `version = "1.0.3"` → `"1.1.0"` only |
| `Cargo.lock` | CONTENT-DIFF — the crate's own version field only |
| `.cargo_vcs_info.json` | CONTENT-DIFF — packaged commit SHA only |
| `src/engine.rs`, `src/engine_public.rs`, `src/engine_tests.rs`, `src/lib.rs`, `HOW_WE_PORTED_CLIPPER2.md`, `src/utils/svg.rs`, `src/utils/timer.rs`, `.cargo-ok`, `.gitignore`, `LICENSE` | **byte-identical** (raw SHA-256 equal) |
| `src/engine_fns.rs`, `src/core.rs`, `src/core_tests.rs`, `src/offset.rs`, `src/offset_tests.rs`, `src/rectclip.rs`, `src/rectclip_tests.rs`, `src/minkowski.rs`, `src/minkowski_tests.rs`, `src/version.rs`, `src/main.rs`, `examples/*`, `src/utils/{colors,file_io,mod}.rs`, `package.json` | **line-ending-only** (CRLF vs LF; content equal after newline normalization — behaviorally identical) |

The `src/clipper.rs` additions, all in the "PolyTree conversion" section beside
`poly_tree_to_paths64`:

- `PolyFace64` — new struct (`node_index`, `depth`, `outer`, `holes`, `hole_node_indices`).
- `poly_path_to_faces64` — new recursive extraction helper.
- `poly_tree_to_faces64` — new public function: flattens a `PolyTree64` into
  solid faces, each owning its immediate holes.

The `src/clipper_tests.rs` additions are `test_poly_tree_to_faces64_groups_immediate_holes`
and `test_boolean_tree_to_faces64_difference_has_one_hole`.

**Upstream corroboration** (commit list on the compare page): the only code
commit in the whole 1.0.3 → 1.1.0 window is `8c556c4` "Add PolyFace64 face
extraction API" (author dgehriger, Jun 7 2026; merged as `184a11b` "Merge PR
#7", Jun 10 2026), refined by `64a9583` "Dedup PolyFace64 helpers onto
`PolyTree64::level/is_hole`" (Jun 10 2026, style-only). The other seven commits
touch only README/funding/`.claude` settings (`2cee11e`, `3dfa4a1`, `c090631`,
`06f4fc2`, `ba79f4a`, `d790a02`) plus the release commit `09e9505`, whose
message states verbatim: "Additive since 1.0.3: poly_tree_to_faces64 flattens a
PolyTree64 into PolyFace64 solid faces…". No engine, offset, or core change
appears anywhere in the window.

## (a) Polygon-op COST at union / difference / intersection / offset call sites

**Verdict: unchanged.**

Everything the hot call sites execute is byte-identical or line-ending-only
between the two versions:

- `offset2_ex` (`crates/slicer-core/src/polygon_ops.rs`) reaches only
  `inflate_paths_64`, `ClipperOffset`, `PolyTree64` (crate `src/offset.rs` —
  EOL-only identical) and, through `clip_polygons`, `boolean_op_tree_64`
  (crate `src/clipper.rs` — unchanged region) into the sweep engine
  `execute_internal` (`src/engine.rs` — byte-identical).
- `clip_polygons` and its delegating wrappers `union`, `intersection`,
  `difference`, `xor`, `union_ex`, `intersection_ex`, `difference_ex`
  (`crates/slicer-core/src/polygon_ops.rs`) call only `boolean_op_tree_64` /
  `PolyTree64` / `ClipType` / `FillRule` — unchanged modules.
- `clip_polylines` reaches `Clipper64`, `inflate_paths_64`; `inflate_once`
  reaches `ClipperOffset`; `validate_polygon_simplicity` reaches `union_64`,
  `area` — all in unchanged modules (`src/engine_public.rs` byte-identical,
  `src/engine_fns.rs` / `src/core.rs` EOL-only).
- Arachne's `preprocess.rs` (`union_ex`, `intersection_ex`, `offset2_ex`) rides
  the same unchanged primitives.

The only new code (`poly_tree_to_faces64` and friends) is additive and **never
called anywhere in this repo** (searched `crates/`), so it cannot perturb
`offset2_ex`'s share of classic-perimeter fuel. Nothing in 1.1.0 can explain or
move the measured 23.7% figure; cost attribution across the bump is apples to
apples.

## (b) Polygon OUTPUT for identical inputs

**Verdict: unchanged.**

All geometry-producing code (`src/engine.rs`, `src/engine_fns.rs`,
`src/core.rs`, `src/offset.rs`, `src/rectclip.rs`, `src/minkowski.rs`) is
byte-identical or newline-only between 1.0.3 and 1.1.0; the sole code delta is
a read-side extraction API over an already-computed `PolyTree64`, which this
repo does not call. Identical code under `#![forbid(unsafe_code)]` produces
identical polygons for identical inputs, so **the bump carries no output-parity
risk and no behavioral comparison was missed in substance** — the missing A/B
(ticket cites "DEV-166") is a process gap only. Ticket 17's measured A/B should
find bit-identical outputs and serve as the empirical confirmation of this
static verdict.

Numbering caveat, stated plainly: in `docs/DEVIATION_LOG.md` the
`check_split_owner` recursion defect is **DEV-173**, and **DEV-166** is the
`support_area_rasterizer = "agg"` macro-block-snapping deviation; the repo
carries no deviation row about the 1.0.3 → 1.1.0 bump itself. The ticket's
"DEV-166" references do not match the deviation log's numbering.

## (c) Unbounded recursion in `check_split_owner`

**Verdict: unchanged** — 1.1.0 did not change its reach or trigger conditions.

- `check_split_owner` and `recursive_check_owners` live in `src/engine.rs`,
  which is **raw byte-identical** (SHA-256 equal) between the packaged 1.0.3
  and 1.1.0. The defect text is therefore literally the same in both, matching
  DEV-173's claim that "Both 1.0.3 and 1.1.0 carry the defect byte-for-byte".
- The defect shape (read from the 1.1.0 source, identical in 1.0.3): in
  `check_split_owner`, the `pts.is_none()` branch recurses into the split's
  `splits` on the **raw, unresolved** `split_idx` *before* `get_real_outrec`
  resolution and *before* the `recursive_split` cycle marker is set (the marker
  is only assigned later, for resolved splits), so a cycle among pts-less
  outrecs recurses without bound; and `is_valid_owner` failure is not a
  rejection — the code re-points `split.owner` and accepts the split anyway,
  able to manufacture the owner cycles the guard exists to prevent.
- Reach is unchanged: `boolean_op_tree_64` → `recursive_check_owners` →
  `check_split_owner`, PolyTree path only (the `clip_polygons` route in
  `crates/slicer-core/src/polygon_ops.rs`, used by the boolean wrappers and
  Arachne preprocessing). `boolean_op_tree_64` itself is untouched by the delta.
- Upstream window evidence: none of the 10 commits between the recorded SHAs
  touches `src/engine.rs` or mentions `CheckSplitOwner`; the recursion defect is
  a port defect against canonical `ClipperBase::CheckSplitOwner`
  (`clipper.engine.cpp`) per DEV-173 and remains live at 1.1.0.

## Limits and caveats

- No v1.0.3 tag exists upstream (tags page lists only `v1.1.0` and `v1.2.0`);
  1.0.3 is pinned via its `.cargo_vcs_info.json` SHA. The GitHub compare page's
  rendered patch failed to load ("comparison is taking too long"), so the
  per-file delta above is taken from the registry trees themselves (the more
  authoritative artifact anyway); the commit list rendered fully and agrees.
- README's test counts (444 → 456) are upstream's own claims, not re-verified
  here (no test runs per ticket rule).
- Upstream HEAD has moved past this window: `v1.2.0` is tagged (Sep 18, 2026)
  and main's README advertises `clipper2-rust = "1.2"` plus an optional
  `using_z` feature. **Not examined** — outside this ticket's 1.0.3 → 1.1.0
  scope; flagged for ticket 17's onward context.
- Method note (research skill): the skill's "spin up a background agent" step
  could not be followed — this environment exposes no agent-spawning tool — so
  the research was executed inline in this session against the same primary
  sources.

## Bottom line

1.0.3 → 1.1.0 is a **purely additive** release (the `PolyFace64` /
`poly_tree_to_faces64` face-extraction API plus docs). Polygon-op **cost** is
unchanged, polygon **output** for identical inputs is unchanged, and the
`check_split_owner` **unbounded recursion** is byte-for-byte identical with
unchanged reach and trigger conditions. The DEV-173 risk posture is unaffected
by the version bump; only a future bump (e.g. toward v1.2.0) needs re-examination.
