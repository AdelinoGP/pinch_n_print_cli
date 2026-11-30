# 185 — `overhang_reverse_threshold` is a dead advisory read with a tighter-than-canonical literal bound

Type: task
Status: resolved
Assignee: wayfinder session (ses_dd1d9aba2ffeMxadmS4VRbZI7V) — claimed & resolved 2026-11-30
Blocked by: —
Map: ../map.md

## Question

Surfaced by [184](184-typed-config-resolution-rejects-real-wire-spellings.md)
while grounding the `float_or_percent` percent-magnitude bounds rule
(2026-11-30). The key is declared and read, but it drives nothing, and its
declared bound is tighter than canonical's.

### What was measured

- `modules/core-modules/arachne-perimeters/arachne-perimeters.toml` declares
  `[config.schema.overhang_reverse_threshold]` as
  `type = "float_or_percent"`, `default = "0.0"`, `min = 0.0`, `max = 10.0`,
  `unit = "mm"`, described as *"Advisory for the G7 test; full steep-detection
  logic is out of scope for packet 151."*
- `modules/core-modules/arachne-perimeters/src/lib.rs` reads it as
  `let _overhang_reverse_threshold = config.require_abs_value(..., nozzle_diameter_mm)`
  and discards the value. A dead read: no decision point consumes it. Its base
  is the nozzle diameter, where canonical's `ratio_over` is `line_width`.
- Canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares it
  `coFloatOrPercent` with `min = 0`, `max_literal = 20`,
  `ratio_over = "line_width"`, and default `ConfigOptionFloatOrPercent(50, true)`;
  `PerimeterGenerator.cpp`'s steep-overhang detection uses
  `threshold = config->overhang_reverse_threshold.get_abs_value(extrusion_width)`,
  with 0 meaning "reverse on every even layer regardless".

### Why it matters

1. **Rule 1 (no declaration-only keys).** The key is in a manifest and read, but
   the read is discarded — it satisfies a parity count without covering the
   behaviour. Ticket 184's fix is what lets canonical's `"50%"` reach this
   read at all (previously the slice aborted at resolution).
2. **Bound divergence.** The port's literal `max = 10.0 mm` rejects values
   canonical accepts up to `max_literal = 20`; and the port's default `0.0`
   differs from canonical's `50%` (0 means "always reverse", so a ported
   behaviour would start in the opposite mode).
3. `classic-perimeters.toml` does **not** declare the key at all, so the
   classic holder's overhang reversal has no threshold input even as an
   advisory declaration.

### What to do

Re-derive the canonical read and decide:
- implement the steep-overhang reversal on the arachne holder (and the classic
  holder if the same behaviour applies) with a non-default-value test that shows
  the threshold changing emitted wall direction; or
- remove the declaration and the dead read, and return the key to the queue as
  unimplemented (Rule 1's prescribed disposition).

Either way, align the literal bound with canonical's `max_literal = 20` or
record the tighter bound as a deliberate divergence with its rationale.

Resolved when the key either drives canonical's steep-overhang reversal with a
non-default test, or is out of the manifest and counted unimplemented — and the
bound/default question is settled either way.

## Answer

**Resolved 2026-11-30 by Rule 1 removal (wayfinder session), no packet and no
new behaviour.** The key drove nothing, and the canonical decision point it
would need is packet-sized, so the ticket's own second option applies: the
declaration and the discarded read are gone, and the feature is returned to the
queue as unimplemented under
[186](186-author-packet-canonical-steep-overhang-wall-reversal.md).

### Re-derived canonical read (before deciding)

- `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declares
  `overhang_reverse_threshold` as `coFloatOrPercent`, `min = 0`,
  `max_literal = 20`, `ratio_over = "line_width"`, default
  `ConfigOptionFloatOrPercent(50, true)` — not the port's `0.0` / max `10.0`.
  The tooltip says value 0 reverses every even-from-GUI layer regardless, and
  that the option is ignored when Detect overhang wall is disabled.
- `detect_steep_overhang` (`PerimeterGenerator.cpp`) resolves
  `get_abs_value(extrusion_width)` (the **per-loop extrusion width**, not the
  nozzle diameter), special-cases `threshold < EPSILON` as steep for both
  contour and hole, then offsets the lower layer's slices by
  `threshold - 0.5 * extrusion_width` and tests the loop against the result.
- `traverse_loops` (classic) and `traverse_extrusions` (arachne)
  (`PerimeterGenerator.cpp`) run the pass only on odd layers and only while
  `overhang_reverse` is on; `detect_overhang_wall == false` marks both contour
  and hole steep, while the `true` arm runs the per-loop test. Arachne's
  supported/unsupported split adds a second arm: any `erOverhangPerimeter`
  portion marks that loop steep regardless of the threshold.
- `reorient_perimeters` (`PerimeterGenerator.cpp`) reverses hole loops when
  `steep_overhang_hole` and contour loops when `steep_overhang_contour`;
  `overhang_reverse_internal_only` suppresses loops containing an
  `erExternalPerimeter` path. Fuzzy-skin loops are forced steep independently.

### Why this session removed instead of implemented

Implementing it is new geometry in **two** existing owners, not config
plumbing: a per-loop contour/hole steep decision in `arachne-perimeters` **and**
`classic-perimeters`; a supported/unsupported split the port does not represent
(it emits a whole `WallLoop`); the per-loop percent base; the
`overhang_reverse_internal_only` and fuzzy-skin arms; and Rule 8's live
differential. `classic-perimeters` has no winding normalization at all today,
so it would also need the contour/hole classification. `SliceRegionView`'s
`prev_layer_boundary` is present only on layers with a non-empty
`overhang_areas` entry (`annotate_overhangs`,
`crates/slicer-core/src/algos/overhang_annotation.rs`), so the packet must
decide whether that presence gate is sufficient for the lower-footprint test
or the host must carry it on every layer. Per the map's Destination, that is a
packet; declaring the key back without the decision point is exactly rule 1's
prohibited disposition. The feature is therefore queued, not silently declared.

### What changed

| file | change |
|---|---|
| `modules/core-modules/arachne-perimeters/arachne-perimeters.toml` | removed `[config.schema.overhang_reverse_threshold]` (type/default/min/max all moot with the behaviour absent) |
| `modules/core-modules/arachne-perimeters/src/lib.rs` | removed the `_overhang_reverse_threshold` read; rewrote the G7 comment to say only the `detect_overhang_wall == false` arm is wired and that ticket 186 owns the threshold arm; updated the `nozzle_diameter_mm` comment |
| `crates/slicer-runtime/tests/integration/manifest_default_reconcile_tdd.rs` | removed the arachne roster row (the test asserts manifest/table set equality) and recorded why |
| `crates/slicer-runtime/tests/arachne_parity_gaps.rs` | removed the stale `threshold_registered` conjunct; the test now pins the live no-detect direction flip and states that the threshold/internal-only arms are ticket 186 |
| `crates/slicer-config/src/resolution.rs`, `crates/slicer-scheduler/src/config_resolution.rs` | updated the motivating comments to the since-removed key (tickets 184/185, queued as 186) |
| `docs/specs/orca-feature-gap/issues/186-...md` | new queue ticket for the packet |
| `docs/specs/orca-feature-gap/map.md` | Decisions-so-far entry |

The live `overhang_reverse` arm is untouched: `g7_reverse` still flips the
outer-wall winding on odd layers when `detect_overhang_wall == false`. Measured
in `arachne_parity_pipeline_overhang_reverse_flips_odd_layer_walls`: signed
outer-wall area `-92.1585` mm² with reversal vs `+92.1585` mm² without.

### Verification (2026-11-30; outputs under `target/test-185-*`, `target/check-*`)

| check | result |
|---|---|
| `cargo xtask build-guests --check` | exit `0` after `cargo xtask build-guests` rebuilt 49 guests (the manifest change invalidated the arachne fingerprint, and ticket 184's `slicer-ir`/`slicer-config` changes had left the whole guest set stale) |
| `cargo check -p arachne-perimeters --all-targets` | ok |
| `cargo test -p arachne-perimeters` | 20 test binaries, 37 passed, 0 failed |
| `cargo xtask test --summary --properties --property M-ARACHNE-{BUILD,CLASSIFY,SEQUENCE} --tier routine` | PASS each (plain `cargo test --features property_testing` reports `missing_property_context`; those three are registry-backed harness tests, not normal libtest entries) |
| `cargo test -p slicer-runtime --test integration manifest_default_reconcile` | 4/4 |
| `cargo test -p slicer-runtime --test arachne_parity` | 14/14 (1 ignored: concentric infill) |
| `cargo test -p slicer-runtime --test arachne_parity_gaps` | 11/11 after the test edit |
| `cargo test -p slicer-runtime --test arachne_parity_round2` | 4/4 |
| `cargo test -p slicer-runtime --test arachne_wall_sequence_e2e_tdd` | 7/7 |
| `cargo test -p slicer-runtime --test executor arachne_perimeters_simple_square` / `arachne_negative_spacing_fatal` | 1/1 each |
| `cargo test -p slicer-runtime --test e2e painted_cube_3mf_reaches_paint_segmentation` | 1/1 — the real Orca 3MF still slices with `overhang_reverse_threshold` in its metadata, now ignored as an undeclared key |
| `cargo xtask check-fmt` | 62 packages clean |
| `cargo xtask check-literals` | 0 violations |
| `cargo xtask check-test-quality --report` | 0 findings |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |

The two test edits are named above; no assertion was weakened to make a
failing check green. The parity-gap test's old premise (threshold registered,
`overhang_reverse` inert) was stale in both halves and is replaced by the
observable direction flip.

### Gaps and follow-ons (Rule 9)

- [186](186-author-packet-canonical-steep-overhang-wall-reversal.md) — the
  packet. It re-adds `overhang_reverse_threshold` **with** the per-loop
  decision point and names the interim Rule-1 exceptions so they do not drift:
  `overhang_reverse_internal_only` (declared on both manifests; discarded by
  arachne, unread by classic), classic's `overhang_reverse`, and classic's
  `detect_overhang_wall` (the `manifest_default_reconcile_tdd` roster records
  both classic keys as `Unread`). Owner: both perimeter generators. Removal
  condition: the packet lands or each key is separately ruled out.
- No live differential was run: there is no behaviour change to differential.
  The bound/default question is settled by removal (the key is no longer
  declared); 186 re-derives canonical's `50%` / `max_literal = 20` and runs the
  Rule 8 differential when the behaviour exists.
- `docs/specs/orca-feature-gap/issues/key-correction-inventory.md` still shows
  this key as a STUB at its 2026-09-01 snapshot; that historical asset was not
  rewritten. This Answer supersedes the row.
