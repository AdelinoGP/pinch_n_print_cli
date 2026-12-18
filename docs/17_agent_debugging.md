# Agent CLI Debugging — `--instrument-stderr`, `dag`, and `diagnose`

This page is a practical guide for LLM agents (and any caller in a stateless
tool-call setting) that need to investigate a slow / failing slice or
introspect the static module DAG without launching a full slice.

The mechanisms are zero-dependency CLI extensions to `pnp_cli`:

| Capability                            | Command                             | Notes                                                  |
|---------------------------------------|-------------------------------------|--------------------------------------------------------|
| Live per-stage / per-module timing    | `pnp_cli slice --instrument-stderr` | Emits the instrumented event stream (schema `"1.5.0"` — see `09_progress_events.md`); composable with `--report`. |
| Sub-module cost attribution           | `pnp_cli slice --profile`           | Fuel per module *and per scope*; ranked table on stderr. |
| Re-read a profile capture             | `pnp_cli profile --from <jsonl>`    | No re-slice. Same table, from an existing capture.     |
| Stage / module / claim introspection  | `pnp_cli dag <subcommand>`          | Manifest TOML only — no WASM compilation.              |
| Manifest validation                   | `pnp_cli module diagnose`           | Structured JSON, exit codes 0 / 1 / 2.                 |

Spec: `docs/specs/_OLD/agent-cli-debugging.md` (superseded spec, retained for the design write-up).
Event contract: `09_progress_events.md`.
Geometry-stage visualization: `docs/19_visual_debug.md`. Use it independently
when the question is where a visible toolpath defect first appears; this guide
remains the surface for timing, DAG, and manifest diagnosis.

## Live slice instrumentation

```
pnp_cli slice \
    --model resources/regression_wedge.stl \
    --module-dir modules/core-modules \
    --output /tmp/out.gcode \
    --instrument-stderr 2> /tmp/events.jsonl
```

Then `tail -f /tmp/events.jsonl` and grep for the event of interest. New
events emitted under the flag:

- `stage_start` / `stage_complete` — `elapsed_ms` on complete.
- `module_start` / `module_complete` — `elapsed_ms` and `wasm_peak_kb`
  (ceiling-rounded KiB; `0` for host built-ins) on complete.
- `module_log` — one event per log record a module wrote through
  `slicer_sdk::host::log`, carrying `level` and `message` alongside the usual
  `module_id` / `stage` / `phase` / `layer_index`. Every occurrence is
  emitted, so `grep '"event":"module_log"' … | jq -s 'group_by(.message) | map({m: .[0].message, n: length})'`
  gives an exact hit count per message. The human-readable stderr channel
  (the `log` facade, filtered by `RUST_LOG`, default `warn`) instead collapses
  identical `(level, message)` pairs to one line and reports the suppressed
  counts once at slice end — use this stream, not that one, when you need
  frequencies.

The existing `phase_*` / `layer_*` / `module_error` / `slice_complete`
events still appear and are unchanged.

To produce both the live JSONL stream and the HTML report on one run,
pass both flags:

```
pnp_cli slice \
    --model resources/regression_wedge.stl --module-dir modules/core-modules \
    --output /tmp/out.gcode --instrument-stderr --report /tmp/report.html
```

### Preparation lifecycle observations (TASK-574 row 5)

**Static DAG introspection is not executed preparation evidence.** Manifest
declarations, `record_edges`, and packet #02 capability metadata describe
capabilities and dependencies; declarations alone never fabricate `Start` or
`Ready`. Use live runtime lifecycle observations for execution evidence, with
the existing instrumented opt-in enabled when elapsed timing is needed.

- **Typed lifecycle records** report `Start`, `Ready`, `NoWork`, `Failure`,
  `Cancelled`, and `Disposed`. Actual states identify the full owner (module id,
  version, and artifact identity). The lifecycle phase — `Preparation`,
  `Consumption`, or `Disposal` — is separate from the ordinary `consumer_stage`.
  `NoWork` has no prepare call.
- **Metadata, not payloads or allocator peaks.** Pieces appear as names and
  lengths only; raw piece bytes never appear in these records. Retained and
  transferred byte gauges measure logical bytes, not allocator peaks.
- **Timing and failures retain their meaning.** `elapsed` is `None` unless the
  existing instrumented opt-in is enabled; measured values come from actual
  call brackets, never synthetic zero durations. Failure records retain the
  original typed `PreparationFailure`, including original `Module` fields such
  as `fatal: false`, or original trap detail.
- **Arena lifetime comes from executor boundaries.** `on_layer_arena` reports
  `Created`, `Committed`, and `Dropped` from real execution, with a drop guard
  ensuring failure or cancellation without commit still reports `Dropped`
  after active calls finish.
- **Synthetic anchored host work is separate.** Its closure reports `Start`
  and `Finished` independently of prepared module calls. `Finished` means
  return or unwind, not success; retaining a plan across that closure is
  lifetime evidence, not evidence of module consumption.

These are runtime trace/observer records (including typed capture records),
**not new `ProgressEvent` JSONL fields or a schema-version bump**. The existing
instrumented stage/module brackets remain separate; do not read lifecycle
records as additional events in the stderr JSONL stream described above.

### Preparation visual execution evidence (Normative)

A `visual-debug` bundle produced from a preparation tap carries two evidence
axes that must not be read as each other. Read `executed_preparation` when the
question is "did this owner actually run"; read `rendered_layer_indices` when
the question is "what did this bundle draw".

- **One record per actually entered successful owner.** Each record is
  `{module_id, module_version, artifact_identity, consumer_stage,
  lifecycle_phase: "preparation", status: "ready", selected_target_count,
  pieces: [{name, length}], elapsed_ms?}`. Records are sorted by the frozen
  identity `(module_id, module_version, consumer_stage, artifact_identity)`.
- **Declared is not executed.** An owner that was declared but never became
  active (`NoWork`), failed, or was cancelled never gets an executed record,
  and disposal records are not executions. A `Ready` observation with no
  matching owner metadata fails the bundle instead of being attributed to a
  guess.
- **`elapsed_ms` is present only when measured.** It exists exactly when the
  lifecycle record carried a measured duration (the existing instrumented
  opt-in); otherwise the key is omitted. There is no synthetic zero and no
  invented high-water mark.
- **`pieces` are names and lengths only** — redacted prepared-piece metadata,
  never bytes, a plan, a store handle, or a codec.
- **`rendered_layer_indices` is not execution evidence.** It is the global
  layer selection the bundle rendered, and `executed_preparation` is never
  filtered to it. A preparation-only capture reports no executed stage ids and
  no executed layer indices at all, because it never enters the Layer stages.

Accounting in the same bundle is logical, not allocator-level:

- **Diagnostic logical bytes** are checked sums of the committed scene's stored
  UTF-8 bytes (scene/view/class/id/label) plus fixed per-item geometry costs:
  8 bytes per `Point2` component (16 per coordinate pair), 4 per
  `global_layer_index`, and 1 per geometry tag/filled flag where applicable.
  They exclude allocator, `Vec`, `Arc`, and piece-storage overhead, are counted
  once per owner/view — never once per rendered layer — and are not a memory
  high-water mark.
- **`transferred_bytes` remains ordinary prepared-piece read bytes only.**
  Requesting a diagnostic view neither adds to that total nor reinterprets it
  as payload.
- **Post-disposal retained bytes are zero.** The owner metadata snapshot
  describes what the private store held before cleanup; after disposal the
  retained gauges are `0`. The typed snapshot `Arc`s the bundle keeps are
  shared immutable scene geometry, not retained plan authority.

`run_slice_preparation_visual_capture` runs the shared validated startup and
committed preparation prefix exactly once — the same prefix the metadata-only
capture uses — and never starts a second slice to compare output, nor reports
metadata as payload. With no stage taps it disposes without creating a
`LayerArena`, entering an ordinary consumer, or running the anchored host
closure. A mixed request's stage taps run through the real selected-layer
truncated closure over the same committed Ready plans; the preparation tap adds
no stage and does not alter that closure.

These are bundle/runtime evidence records, not `ProgressEvent` JSONL fields,
and no canonical-parity or measurement claim follows from them without its own
evidence.

## Fuel profiling — `--profile`

`--instrument-stderr` ranks *modules*. `--profile` says what inside a module
costs, and does it with a signal that a noisy developer machine cannot corrupt.
Design and rationale: `docs/adr/0055-fuel-based-module-profiling.md`.

```
pnp_cli slice \
    --model resources/regression_wedge.stl \
    --module-dir modules/core-modules \
    --output /tmp/out.gcode \
    --profile 2> /tmp/profile.jsonl
```

The ranked table goes to **stderr** at slice end (G-code owns stdout), after
the JSONL stream:

```
=== fuel profile (ADR-0055) ===
units: fuel = executed wasm instructions (deterministic; mark overhead costs no fuel)
total: 12,943,955,254 fuel across 15 module(s)

com.core.classic-perimeters                fuel  11.6%     1,500,901,794  calls 200
  polygon_ops::offset2_ex                    7.4%       961,313,415  calls 560
  polygon_ops::offset                        2.1%       275,727,712  calls 2200
  polygon_ops::clip_polygons                 0.8%        97,614,703  calls 880
  <module self>                              1.3%       166,245,964

units: wall-clock accumulated thread-time, not run wall
(native host built-ins are NOT fuel-metered; parallel activations are summed)
total: 916.6 ms across 5 built-in(s)

host:slice                                 wall  61.6%          564.6 ms  calls 1832
  polygon_ops::offset                       56.1%          514.6 ms  calls 780
  polygon_ops::clip_polygons                 5.0%           45.7 ms  calls 1049
  <module self>                              0.0%           74.2 us
```

Reading it:

- **Two sections, two units, two denominators.** Guest modules are ranked by
  wasmtime fuel; host built-ins (`host:slice`, `host:shell_classification`,
  `host:paint_segmentation`, …) are native `slicer-core` code that wasmtime does
  not meter, so they can only be ranked by wall-clock. They share the
  `polygon_ops::*` vocabulary but are never mixed into one ranking — each
  section's percentages are shares of *its own* total.
- **The wall columns are accumulated thread-time, never wall.** Each value
  sums one span per completed activation, and `flush_native`
  (`crates/slicer-runtime/src/profiling_report.rs`) adds concurrently-running
  rayon worker activations too, so a run-wide wall total can exceed the whole
  run's wall-clock by roughly the mean concurrency — a 240-layer benchy once
  read `polygon_ops::closing_ex` at ~34 s inside a `host:slice` block whose
  `module_complete` was 3,889 ms of real wall. Use it to rank scopes (work
  share) and never compare it to `module_complete`/phase walls or process CPU;
  wall claims need a same-run stopwatch bracket from `--instrument-stderr`.
- **Percentages decompose exactly.** A module's scope rows plus its
  `<module self>` row sum to the module's own percentage. `<module self>` is
  `module total − Σ scope self` — the module's own code plus anything it called
  that carries no marks. A large `<module self>` means the cost is somewhere
  that is not yet marked, not that the module is cheap.
- **`calls` on a scope row** counts scope activations, not dispatches; `calls`
  on a module row counts dispatches.
- **`host:native`** is the fallback bucket for marked native geometry that no
  host built-in bracket claimed (e.g. reached from the per-layer tier). It is
  attributed honestly rather than credited to whichever built-in ran last.
- Rows and ties are sorted deterministically (cost descending, then id), so two
  runs of one workload render identically and `diff` is a valid A/B tool.

### The observer-effect contract (read before quoting a number)

- **Fuel ratios are exact.** A scope mark is a host call, and host calls burn no
  fuel, so measuring cannot perturb the fuel it measures. Fuel is also a
  deterministic instruction count: identical across runs and across machines,
  given identical guest inputs. An A/B on fuel is a comparison, not a hypothesis
  test.
- **Wall-clock under `--profile` is inflated** — every mark costs a guest→host
  transition and the marked primitives sit in hot loops. Treat the wall-clock
  section and the wall columns as *indicative only*: use them to see which
  scopes dominate, never as an absolute timing. **Absolute milliseconds come
  from a profiling-off run** (`--instrument-stderr` alone).
- **Wall columns are accumulated thread-time, never wall.** Inflation is not
  the only reason: each column also sums one span per completed activation
  across *every thread*, so a run-wide value can exceed the run's own
  wall-clock by the mean concurrency (detail above). A wall claim needs a same-run
  `--instrument-stderr` bracket, not a profile-table column.
- Fuel metering costs throughput, which is why it rides its own flag: a plain
  `--instrument-stderr` run is completely unaffected, and so is a run with no
  flags. Without `--profile`, no `profile_summary` event is emitted and no
  event carries a `profile` or `profile_scopes` key.
- Fuel is deterministic *given identical guest inputs*. DEV-093 currently makes
  guest inputs vary run to run on a handful of layers, so whole-slice totals can
  drift slightly until that is fixed.

### `--profile-verbose`

Aggregation is the default: a 0.2 mm slice of a typical fixture emits thousands of
`module_complete` events, and hanging a scope array off each of them would force
every consumer to write a reducer before reading anything. `--profile-verbose`
is the opt-in for the opposite question — *which single call* was pathological —
and mirrors `--report-verbose`. It attaches one call's fold to each
`module_complete` as `profile_scopes`, and needs the instrumented tier
(`--instrument-stderr`) to be the visible stream — the Core tier emits no
`module_complete`, so the parked detail would never be claimed:

```
pnp_cli slice … --profile --profile-verbose --instrument-stderr 2> /tmp/p.jsonl
jq -c 'select(.profile_scopes.scopes | length > 0)
       | {m: .module_id, layer: .layer_index, fuel: .profile_scopes.call_fuel}' /tmp/p.jsonl \
  | sort -t: -k3 -rn | head
```

### JSONL surface (schema `1.5.0`)

Additive on top of `1.4.0`; a consumer that ignores unknown event types and
unknown keys is unaffected. `PROGRESS_EVENT_SCHEMA_VERSION` (see
`crates/slicer-runtime/src/progress_events.rs` and `09_progress_events.md`)
is the single source for the current value.

- `profile_summary` — exactly one per profiled slice, emitted at slice end and
  strictly **before** `slice_stats` / `slice_complete`, so a consumer that stops
  reading at `slice_complete` never misses it. Carries the whole run's fold in a
  `profile` object: `{fuel_total, wall_total_ns, modules: [{module_id, unit,
  calls, total_fuel, total_wall_ns, self_fuel, self_wall_ns, scopes: [{scope,
  scope_id, calls, self_fuel, total_fuel, self_wall_ns, total_wall_ns}]}]}`.
  `unit` is `"fuel"` or `"wall_ns"` — always branch on it before comparing rows.
  The `wall_ns` fields are accumulated thread-time, not run wall: every
  activation's span is summed and parallel activations are added, so a run-wide
  value can exceed the run's own wall-clock by the mean concurrency (see the
  observer-effect contract above).
- `profile_scopes` on `module_complete` — `--profile-verbose` only.

### `pnp_cli profile --from`

A profiled slice is expensive; re-running one to look at the numbers again is
the mistake this command exists to prevent. Same ergonomic as
`cargo xtask test --summary-from`: the work already landed on disk, so read it.

```
pnp_cli profile --from /tmp/profile.jsonl          # the ranked table
pnp_cli profile --from /tmp/profile.jsonl --json   # the payload, for jq
pnp_cli slice … --profile 2>&1 | pnp_cli profile --from -
```

It tolerates everything a stderr capture picks up alongside events (startup DAG
advisories, `env_logger` lines, blanks) and scans for the `profile_summary`
line. If a capture holds several runs, the last summary wins. A capture taken
without `--profile` fails with a message naming the missing flag rather than
rendering an empty table that would read as "nothing was slow".

## DAG introspection

All `dag` subcommands take `--module-dir <PATH>` (repeatable),
`--no-default-module-paths`, `--no-integrated-modules`, and optionally
`--model <PATH>` (for
attaching per-object context to the output). They never compile WASM:
the loader reads TOML manifests and checks same-stem `.wasm` existence
only. Response latency is not measured; the design intent is
sub-100 ms regardless of module count (`run_dag_*` in
`crates/slicer-scheduler/src/dag_cli.rs`).

### `dag stages`

Every stage with its tier, module count, and distinct claim count.

```
pnp_cli dag stages --module-dir modules/core-modules --no-default-module-paths
```

### `dag stage <id>`

Full detail for one stage — every module's claims, IR access masks,
`requires_modules`, `after` / `before` soft-order declarations, priority, and
the intra-stage serial edges with flattened reasons (`"ir_write_read: <path>"`,
`"explicit_requires"`, `"soft_ordering:after"`, or `"soft_ordering:before"`).

<!-- VERIFY: the stage-detail output also carries a `config_keys` field,
     but `run_dag_stage` (`crates/slicer-scheduler/src/dag_cli.rs`)
     hardcodes it to an empty vec — the Producer abstraction does not
     surface config schemas, so this field is always empty today. -->

```
pnp_cli dag stage "Layer::Infill" --module-dir modules/core-modules
```

Stage ids are the canonical scheduler ids (with `PrePass::`, `Layer::`,
`PostPass::` prefixes — same as `STAGE_ORDER` in
`crates/slicer-scheduler/src/execution_plan.rs`).

### Slice-mutator diagnosis (packet 60 / ADR-0077)

The two whole-print slice-mutation seams are `PrePass::SliceTransform` (runs
immediately after `PrePass::Slice`, before overhang/shell/paint/support/seam
analysis) and `PrePass::SlicePostProcess` (last PrePass stage, before Tier 2).
Both are module-targetable and can be inspected without a special tool:

- `pnp_cli dag stage "PrePass::SliceTransform"` (and the `SlicePostProcess`
  id) shows each module's declared `SliceIR` access, `after` / `before` soft
  hints, priority, and the flattened serial-edge reasons. A `soft_ordering:*`
  row explains an order that priority alone would not produce.
- `pnp_cli visual-debug` accepts both ids as Blackboard-read
  `CapturedIr::Slice` taps; the capture is the committed whole-print `SliceIR`
  after that stage, so a wrong polygon is attributable to the stage that
  produced it. See `docs/19_visual_debug.md` §"Supported And Rejected Taps".

A mutual `SliceIR` read-modify-write pair on these stages has no synthetic
`IrWriteRead` edge (`stage_allows_shared_path_chain` in
`crates/slicer-scheduler/src/dag.rs`); if two modules run in an unexpected
order, check their `after` / `before` declarations and `priority` before
suspecting the topological sort.

### `dag depends <module-id>`

Upstream and downstream edges for a single module, computed across the
full module set so edges that cross stage boundaries are visible (each
edge carries `from_stage` and `to_stage`).

```
pnp_cli dag depends "com.core.gyroid-infill" --module-dir modules/core-modules
```

`--model <PATH>` attaches the model's object ids to the output's
`object_ids` field for downstream correlation.

### `dag claims`

Every claim with its holders, requesters, and an `interchangeable` flag
that is `true` when more than one module declares the same claim in
`claims.holds` (the scheduler picks one holder per region; multiple
holders make them interchangeable).

```
pnp_cli dag claims --module-dir modules/core-modules
```

## Diagnose

Run the manifest-loading and DAG-validation passes against a module
tree and emit `{pass, modules_loaded, stages, modules: [{id, provenance}],
diagnostics: [...]}` to stdout. `modules` holds one entry per surviving
module in report order, with `provenance` ∈ `"integrated"` / `"external"`.
`--no-integrated-modules` disables the integrated-module tier (tier 5)
entirely; it composes with `--no-default-module-paths` (neither implies the
other). A provenance-aware shadow warning appears in `diagnostics` (level
`warning`): `external module X shadows integrated module X`. Exit codes:

- `0` — `pass: true`, no errors.
- `1` — at least one `error`-level diagnostic. This includes an unreadable
  `--module-dir` root (nonexistent, permission denied, not a directory):
  that root is skipped and reported as an `error`-level diagnostic naming
  it, not a hard failure — other roots are still scanned (`discover_manifest_paths`
  failure is pushed into the report's diagnostics and scanning continues).
  It also includes a malformed external manifest file (bad TOML, a missing
  `[stage]` section, a missing companion `.wasm`): a malformed external manifest
  is reported as an `error`-level diagnostic plus a `skipped` row and the scan
  continues — it is not a hard failure.
- `2` — the module loader itself failed at a hard boundary
  (`load_modules_from_roots_with_integrated` returned `LoadError`). Exactly
  two shapes remain hard failures: an integrated tier-5 registration's own
  manifest failing ingestion — a build-time invariant, not user input
  (ADR-0056) — or a disk manifest that violates one of the three
  ADR-mandated fatal invariants (`CorePriorityMismatch`,
  `CommunityPriorityBelowFloor`, `PaintOnlyWithoutRegionSplit`); the command
  prints the error to stderr and exits.

```
pnp_cli module diagnose --module-dir modules/core-modules
```

## Worked example — find a slow module

1. Run with `--instrument-stderr` and redirect stderr to a file.
2. `grep '"event":"module_complete"' /tmp/events.jsonl | jq -s 'group_by(.module_id) | map({m: .[0].module_id, total: (map(.elapsed_ms) | add)})'`
3. Pick the module with the highest total `elapsed_ms`.
4. `pnp_cli dag depends <that-module-id> --module-dir modules/core-modules`
   to see what feeds it and what it feeds.
5. `pnp_cli dag stage <its-stage> --module-dir modules/core-modules`
   to see config keys, IR access, and intra-stage edges.
6. If the wiring looks fine, the cost is intrinsic to the module. Re-run with
   `--profile` and read the module's scope rows: a dominant `polygon_ops::*`
   row points at clipper2 work, while a dominant `<module self>` says the cost
   is in the module's own code and no existing mark covers it.
7. To check whether a change helped, compare **fuel**, not milliseconds — it is
   exact and machine-independent, so a 3% improvement is visible where
   wall-clock noise would swallow it whole.
