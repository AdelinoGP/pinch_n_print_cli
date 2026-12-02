# 159 — Gate: merge closed `perf-vs-orca` and `proptest-openrscad` into `orca-feature-gaps`

Type: task
Status: resolved
Assignee: wayfinder session (2026-12-02) — claimed and resolved
Blocked by: —
Map: ../map.md

## Question

**Manual Phase 2 synchronization gate (HITL / user-triggered):** wait until both `perf-vs-orca` and `proptest-openrscad` have fully closed and merged into `origin/master`, then bring `orca-feature-gaps` up to date with that settled `origin/master` so Phase 2 rewrites all 52 draft packets **once** against the final codebase.

User ruling (2026-11-23): `orca-feature-gaps` returns to main development only after `perf-vs-orca` and `proptest-openrscad` are fully closed and merged. Running Phase 1 (`149`, `123`, `151`–`158`) immediately while gating Phase 2 packet rewrites (`160` and its graduated batch tickets) on this ticket prevents paying twice for SOTA 2-file rewrites against a moving target.

### Checklist to close this gate

1. **Confirm both upstream workstreams are closed and merged to `origin/master`:**
   - `perf-vs-orca` closed & merged to `origin/master`
   - `proptest-openrscad` (remaining packets through `17`) closed & merged to `origin/master`
2. **Merge `origin/master` into `orca-feature-gaps`** and resolve any conflicts cleanly (re-verifying no dual/stale seams are re-introduced).
3. **Verify branch health after the final merge:**
   - `cargo check --workspace --all-targets` exits `0`
   - `cargo xtask build-guests --check` exits `0` (rebuild if stale)
   - `cargo xtask check-literals` and `cargo xtask check-fmt` exit `0`
   - Re-run affected test suites (or `cargo xtask test --summary --workspace`) if the final merge touched code overlapping `orca-feature-gaps`.
4. **Record the late-merge delta:** diff `f899cdf2..origin/master` (or the commit `154`/`155`/`158` audited against) and list any **new** architectural changes, ADRs, renamed/deleted symbols, WIT bumps, or config keys that landed during the final tail of `perf-vs-orca` and `proptest-openrscad`, so [160 — Graduate Phase 2 SOTA packet re-authoring batches](./160-graduate-phase2-sota-packet-reauthoring-batches.md) can fold that delta straight into the Phase 2 batch briefs without re-running `154`/`155`/`158` from scratch.

### Resolution

Closed when the final merge commit SHA on `orca-feature-gaps`, the settled `origin/master` SHA, gate results, and the late-merge delta summary are recorded in `## Answer` (and `map.md` `## Decisions so far` is updated).

## Progress (2026-11-26)

**Verdict: the PR #11 merge does not satisfy this gate. It remains open on the
`proptest-openrscad` half and on the late-merge delta (checklist item 4).**

1. Upstream workstreams:
   - `perf-vs-orca` — **satisfied.** Closed by human ruling in `6af5186f`
     (`tracker(perf): close perf-vs-orca map by human ruling`) and merged
     through PR #10 (`7b4c5781`), both on `origin/master`.
   - `proptest-openrscad` — **not satisfied.** Packets 01–14 are implemented
     on `origin/master` (their evidence files are under `docs/testing/`, e.g.
     `proptest-support-modules-evidence.md`). Packets 15 and 16 are implemented
     only on `origin/feature/proptest-openrscad`: `4badb776`
     (`pbt-layers-seams`), `b630c7b9`, `4b7062a9`, `ec2de14c` (`pbt-io-gcode`)
     are all *not* ancestors of `origin/master`. Packet 17
     (`pbt-ci-closure`) has no implementation commit anywhere, and
     `docs/testing/proptest-rollout-evidence.md` does not exist. Re-derive
     these four checks at claim time; they move.
2. Branch sync — **satisfied in the opposite direction.** PR #11 merged
   `orca-feature-gaps` into `master` (`4dcc2e32`) rather than merging
   `master` into the branch; the branch is now a strict ancestor of
   `origin/master` and was fast-forwarded to it. No branch merge is needed when
   packets 15–17 land; a fast-forward is enough.
3. Branch health — **verified** at `5b9d6147` (the `4dcc2e32` tree plus the
   ticket-163 docs commit): `build-guests --check` exit `0`, `check-literals` 0
   violations, `check-fmt` 62 packages clean, `clippy --workspace
   --all-targets -- -D warnings` exit `0`, `check-test-quality --report` 0
   findings. See ticket 151's Answer for the log paths.
4. Late-merge delta (`f899cdf2..origin/master`) — **not yet recorded.** This is
   the closing deliverable; it must list the new ADRs, renamed/deleted symbols,
   WIT bumps and config keys from the `perf-vs-orca` tail, `proptest-openrscad`
   packets 15–17, and the PR #11 merge itself.

## Answer

**Resolved 2026-12-02. The gate is satisfied.** SHAs below were read after
`git fetch` on 2026-12-02; they are ledger facts, so re-derive them before
relying on them.

1. **Upstream workstreams closed and merged.**
   - `perf-vs-orca` merged earlier via PR #10.
   - `proptest-openrscad` packets 15–17 are on `origin/master`: PR #12
     (`fd9d5463`) plus the packet-17 closure commits (`85f0d9c4` …
     `e213f3c7`). `docs/testing/proptest-rollout-evidence.md` exists.
2. **Branch sync.** `origin/master` (`e5da8dca`) is an ancestor of
   `orca-feature-gaps` HEAD (`088bfed6`), via merge `823b44f4`. No further
   merge is needed.
3. **Branch health at `088bfed6`:**
   - `cargo check --workspace --all-targets`: exit 0
   - `cargo xtask build-guests --check`: exit 0
   - `cargo xtask check-literals`: exit 0
   - `cargo xtask check-fmt`: exit 0

   Logs are `target/gate-{check,guests,literals,fmt}.log`. I did not re-run
   test suites: the last merge was already verified in the map's 159 note
   (check green, 49 guests rebuilt fresh), and no code changed since.
4. **Late-merge delta `f899cdf2..origin/master`.** 176 commits, 32 of them
   on the first-parent line. The diff spans PR #11's branch work and the
   upstream tail. Provenance is per `git log -S`.

   **ADRs:** none added. 0066 and 0074 changed only in link repoints
   (`990a83fd` archived completed plans under `docs/specs/_OLD`).

   **WIT:**
   - `prepass-support-geometry` 2.0.0 → **2.1.0**, which adds
     `print-plane-occupancy: list<support-analysis-plane-entry>` (`7006e5f0`,
     t148 print-plane carve).
   - `ir-types.wit` adds `overhang-band-width-mm()` (`59be878f`, t142
     overhang quartile from signed distance).
   - New package `slicer:plugin-pages@1.0.0` and world
     `gcode-postprocess-plugin`, i.e. GCodePostProcess plus `page-data`
     (`e5da8dca`, upstream ticket 11 Wasm plugin host ABI).

   **Config keys:**
   - **Belt printer** (upstream ticket 10, `d5c68633` … `7ab83c5a`):
     - `belt_printer`, `belt_slice_rotation(_angle)`, `belt_z_shift` and
       `belt_support_floor_offset` are declared on skirt-brim, wipe-tower and
       both support planners;
     - `belt_purge_tower_*`, `belt_frame_tilt_*`, `belt_printer_infinite_y`,
       `build_plate_tilt_x/y` and `gcode_remap_x/y/z` are host keys;
     - belt brim, support floor and purge prism are in the modules.
   - **IMEX multi-gantry** (upstream ticket 09, `a72bf524`): `is_imex`,
     `imex_gantry_count`, `imex_tools_per_gantry`, `imex_tool_layout`,
     `imex_nozzle_clearance_x`, `imex_mode_*`, `printer_extruder_id`.
   - **General flush-into** (`a501b234`, upstream ticket 10 piece 5):
     `flush_into_infill/support/objects` on wipe-tower. This is where draft
     packet 40's "already live" keys came from.
   - **Branch work in PR #11:**
     - the six `*_filament_id` selectors (`795f98a3`);
     - `nozzle_temperature_range_high` plus the flush fallbacks (`5f0a8501`);
     - skirt-brim `brim_object_gap`, `min_skirt_length` and
       `initial_layer_print_height` (`00ab459c`, t135);
     - the `fan_min_speed` re-typing (`95489769`);
     - `skirt_speed`, `wipe_speed` and `wipe_tower_max_purge_speed` ranges
       aligned to canonical minimums.

   **Deleted:** the production-dead overlay engine (`8821b30f`, ticket 162).

   **New spec packets:** `support-generation-remediation_07_organic-tree-engine`
   and `test-quality-remediation_15` … `_28`.

   **No** new crates (other than the `gcode_stamp` plugin test fixture) and
   **no** stage-enum or `STAGE_ORDER` changes.

   **Phase 2 impact.** 158 audited HEAD, which already contains all of the
   above, so its rows stand. The new surfaces each Phase 2 brief must
   account for are:
   - belt keys and modules → 209, 210, 213;
   - IMEX tool/gantry layout → 214, 215, 222;
   - the plugin `gcode-postprocess-plugin` world → 216;
   - `print-plane-occupancy` → 213;
   - `overhang-band-width-mm` → 211, 215.

   Pointers have been added to those tickets.
