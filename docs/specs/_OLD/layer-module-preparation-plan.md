# Generalized private Layer-module preparation

Status: **Approved source plan — ready for packet generation.** The interview
decisions, consolidated interface, acceptance witnesses, and dependency map are
confirmed as a complete design. Production implementation has not begun.

Decision record: [ADR-0066 — Private preparation belongs to the consuming Layer module](../../adr/0066-private-layer-preparation-capability.md).

## Goal

Replace lightning-specific host algorithm ownership with a generalized mechanism
through which a `Layer::*` module can prepare whole-print data before layer
execution and consume its immutable plan during ordinary layer processing.

Lightning is the motivating migration. The mechanism must be usable by Layer
stages beyond infill and by external as well as integrated modules.

## Settled requirements

- **Layer lifetime:** preserve run-to-completion `LayerArena` ownership. Do not
  introduce between-stage whole-print barriers or retain unfinished layer arenas.
- **Preparation timing:** run preparation in late PrePass, after the relevant
  completed analysis and final region-resolved prepass geometry are available,
  before Layer execution begins.
- **Algorithm ownership:** preparation and plan interpretation belong to modules.
  Investigate module-owned payload formats first; host-defined geometric plans
  are a fallback only if the module-owned approach proves infeasible.
- **Private ownership:** the preparation mechanism is reusable across Layer
  stages, but an individual plan is private to its planner–consumer relationship.
  Unrelated modules do not consume that plan. Shared plans were permitted as an
  alternative if demonstrably simpler; the design comparison found additional
  provider-resolution and format-compatibility machinery rather than a simplicity
  advantage.
- **Automatic activation:** selecting a Layer module automatically selects its
  preparation. Users do not configure the halves independently.
- **One artifact:** whole-print preparation and ordinary Layer processing belong
  to the same selected module artifact. An executable capability pilot is the
  first implementation gate before migrating lightning.
- **Immutable consumption:** Layer execution consumes prepared immutable data;
  preparation does not depend on preserving a live module instance across calls.
- **Whole-print read context (Q7):** preparation may inspect declared, completed
  PrePass inputs across the whole print, including regions where its module is
  not selected. Selection targets and their effective configuration are described
  separately. Read access does not grant output ownership.
- **Owner-wide plan reads (Q8):** an ordinary Layer call may read any portion of
  its owning module's immutable prepared plan through bounded reads. The host
  does not restrict private plan reads to the current layer.
- **Required success (Q9):** a preparation-capable module requires successful
  preparation before Layer execution. Failed or missing preparation stops the
  slice. Successful empty/no-work preparation is a valid, explicit outcome and
  must be distinguishable from preparation that did not complete.
- **Named opaque pieces (Q10):** a prepared plan is a private name-to-bytes
  collection. The module defines piece names and encoding. The host does not
  interpret names as layer/region addresses or inspect their geometric meaning.
  An empty collection published by successful preparation explicitly means no
  work. Consumers open pieces and read bounded ranges.
- **Print-scoped memory (Q11):** host memory retains the immutable plan for the
  current print, including any anchored Layer invocations that consume it. Release
  storage on completion or abort. Account for retained size and bounded transfers;
  the capability pilot must measure these costs. Disk spilling and cross-print
  caching are outside the chosen initial storage contract.
- **One-call publication per piece (Q12):** publish each unique piece name and its
  complete bytes in one call. Duplicate names are contract errors. Publish the
  collection atomically only after successful preparation; discard all staged
  pieces on failure. Module authors partition large data into additional pieces
  rather than relying on an append/open/close writer lifecycle.
- **Independent framework completion (Q13):** the generic framework may complete
  on its own contract acceptance. A lightning *strategy* change and the host-path
  retirement that would carry it remain blocked until a canonical-correct
  late-PrePass input strategy is demonstrated. By the 2026-10-20 ADR-0066/0029
  amendments, an *ownership move* — relocating the existing planner unchanged —
  is authorized instead by recorded behavioural equivalence to the live producer.
  A failed geometry proof returns a strategy migration for a design decision;
  approximate geometry is not a fallback.
- **Separate routing prerequisite (Q14):** the full-identity routing/configuration
  repair is separate blocking work. Preparation integration cannot complete until
  that prerequisite is implemented and verified; its defects must not be copied
  into the new preparation contract.
- **Selected work only (Q15):** prepare a module once if it has eligible selected
  work anywhere in the print; skip preparation when it has none. Ordinary Layer
  invocations of a preparation-capable module also use the shared eligibility
  rules and are skipped where it has no eligible work. Eligibility must cover
  module-backed non-fill stages, merged perimeter sources, support carriers,
  raft work, and anchored invocations rather than only fill-holder strings.
- **Accounting first (Q16):** record retained plan size and transfer sizes,
  validate byte-range and length arithmetic, and measure these costs in the pilot.
  The initial framework adds no retained-plan quota.
- **Metadata diagnostics (Q17):** the initial choice covers preparation lifecycle,
  owner, declared inputs, selected-target summary, piece names/sizes, and timing
  when instrumented. Q18 expands this baseline with plan visualization.
- **Plan visual debugging (Q18):** include a generic, optional module-supplied
  visual projection mechanism and integration with existing `visual-debug`
  bundles in framework scope. The gated lightning migration must expose useful
  plan geometry for comparison with emitted infill. Visualization support is
  optional for other preparation-capable modules, including non-geometric plans.
- **XY plan views first (Q20):** initial plan visualization is top-down XY for
  selected layers. Front/side plan projections are a later extension.
- **Committed diagnostic snapshots (Q21, clarifying Q19):** match the existing
  post-commit capture model. When visual capture is requested, preparation emits
  a standard host-readable diagnostic projection alongside its private plan.
  Publish the projection atomically with successful plan publication, then let
  `visual-debug` capture and render it. There is no separate visualization export
  or post-preparation call back into the module. Normal slices do not request
  diagnostic geometry.
- **Direct lightning retirement (Q22):** when the gated migration lands, remove
  the old producer, typed `LightningTreeIR` path, and shared
  `lightning-tree-segments` accessor outright. There is no deprecation period,
  compatibility shim, or silent empty-result fallback. Update affected contracts,
  bindings, and guests as part of the same migration; framework introduction
  remains additive for ordinary modules.
- **Lightning placement:** retain cross-layer preparation before the Layer tier;
  moving lightning generation into `LayerFinalization` is not the chosen approach.

## Packaging decision — agreed

### Chosen: one artifact with a preparation capability

The selected Layer module owns both whole-print preparation and per-layer
consumption. A manifest-declared preparation capability accompanies its ordinary
scheduled-stage export. The host retains module-defined plan data after
preparation completes. The consolidated contract uses independently versioned
capability transport; the executable pilot must prove its WIT composition.

This requires extending the existing module contract, macro-generated exports,
typed WASM dispatch, and native registration. It avoids independently selected
planner artifacts and producer/consumer payload-version negotiation.

### Rejected alternative: automatically paired companion planner

A separate module in a generic late-PrePass stage produces a private plan for
its declared Layer consumer. This follows the existing single-stage-per-module
model but requires a dependency and compatibility contract between the pair.

**Decision:** the user selected one artifact in interview Q6, including an
executable WASM/native pilot before lightning migration. "Layer preparation"
and "prepared layer plan" replace the packaging-oriented working term
"Layer preparation pair" in `CONTEXT.md`.

## Design tree

The interview resolves prerequisites before their dependent choices. Source-code
facts are investigated rather than delegated to the user as questions.

| Decision branch | Current state | Dependent decisions |
|---|---|---|
| Preparation timing and arena lifetime | Settled above | Input availability; permitted algorithms |
| Private ownership and automatic activation | Settled above | Owner identity; access enforcement |
| One artifact or companion planner | Settled: one artifact (Q6) | Export contract; registration; payload compatibility |
| Preparation targets | Separate routing prerequisite (Q14); selected work only (Q15) | Precise shared projection acceptance; full identity; non-region invocations |
| Input visibility and configuration | Whole-print declared context (Q7); shared projection is a separate blocking prerequisite (Q14) | Concrete projection exported by prerequisite; integration witnesses |
| Plan addressing and access | Owner-wide reads (Q8); module-named opaque pieces (Q10) | Contract below, subject to final confirmation |
| Failure semantics | Required success (Q9); atomic publication (Q12) | Contract below, subject to final confirmation |
| Resource ownership | Print-scoped host memory (Q11); accounting first (Q16) | Contract below; pilot measurements |
| Lightning input fidelity | Explicit migration gate (Q13); framework may complete independently | Wall-inset geometry; shell/paint preservation; canonical witnesses |
| Compatibility and migration | Additive framework; direct gated lightning retirement (Q22) | Combined-export pilot; affected-contract inventory at migration |
| Diagnostics and acceptance | Metadata (Q17); plan visuals (Q18); XY (Q20); committed snapshots (Q21) | Contract and acceptance below, subject to final confirmation |
| Final approval | Approved in interview Q23 | Packet-generation-ready source plan |

## Consolidated framework contract — for final confirmation

The following names describe **new interfaces to implement**, not existing SDK
or WIT functionality. The capability pilot fixes generated binding composition;
it may refine mechanical type placement without changing these semantics.

### Declaration, exports, and authoring

- `[stage]` remains singular. Preparation is a declared lifecycle capability of
  that stage's module, not an additional scheduled-stage membership.
- Add a separately versioned `slicer:layer-preparation` WIT package, initially on
  the nonzero-major `1.0.0` track. It defines the preparation export, imported
  host-owned input/output resources, and owner-private plan reads. Canonical WIT
  lives under `crates/slicer-schema/wit/`.
- The module manifest gains an optional `[preparation]` declaration identifying
  the qualified preparation interface, preparation IR read permissions, and
  supported named visual views. These are parsed, stored, and validated rather
  than tolerated as unknown metadata. Ordinary stage IR permissions stay distinct
  from preparation permissions. Existing declared config-key filtering applies
  to both calls; each region gets its effective config through the shared
  full-identity projection.
- Manifest declaration and compiled export metadata must agree. A declared
  preparation export that is missing or incompatible fails before execution.
  A module author cannot opt in through an undetected extra method or export.
- The SDK exposes a required `prepare_print(input, output)` method for opted-in
  modules. It has no default successful implementation. An explicit macro opt-in
  binds that method and the ordinary Layer method into the same artifact. The
  exact macro spelling is established by the pilot's compiled example.
- Preparation receives a whole-print input view and a private plan-output
  builder. It does not use one print-wide constructor config as a substitute for
  effective per-region settings. Ordinary Layer calls retain their per-call
  construction through `from_config`.
- Generate equivalent native preparation and Layer adapters from the same module
  source. The frozen selected binding supplies both calls. An external override
  replaces preparation and consumption together through existing module-id
  search precedence; the host never mixes the halves from different artifacts.
- Plain module worlds and stage signatures acquire no mandatory preparation
  export or plan-read parameter. Prepared guests compose the ordinary stage
  contract with the new capability imports/export. The host registers the needed
  typed imports for each invocation. The pilot must prove this composition with
  real resources and a plain pre-existing guest, not only an import-free WIT stub.
- Host-owned resources are declared in imported interfaces. Native/WASM adapters
  follow the existing canonical type-remapping seam; opaque plan bytes, not a
  resource-table index, survive between calls.

### Scheduling and input visibility

1. Complete the PrePass products used by selection, including paint/modifier
   materialization and relevant support/anchored-entity products. Compute the
   shared selection/configuration projection from the committed layer plan,
   region mapping, slices, and applicable late products.
2. For each preparation-capable module with eligible work, invoke preparation
   once over the whole print. Use a deterministic serial order based on the
   frozen module identities. Each preparation reads only completed PrePass
   products and writes its own private output; there are no dependencies on
   another module's prepared plan.
3. Validate and publish each successful plan. All required preparations must be
   ready before any ordinary or anchored Layer invocation begins.
4. Execute ordinary layers run-to-completion with fresh call-local views of the
   owner's immutable plan. Execute applicable anchored invocations using the
   same prepared owner data and selection contract.

`PrintPreparationView` must separate **read context** from **selected targets**:

- Read context spans the committed global-layer schedule and declared whole-print
  region/geometry/analysis views. Surface classification and enriched slice data
  need explicit guest projections; simply adding a host-side borrow is not
  completion. Mesh queries, shell/bridge information, seam/support products, and
  region configuration use typed, declaration-gated views appropriate to the
  existing IR contracts.
- No view represents future perimeter, infill, or other unfinished Layer output
  as if it were already available. Typed optional PrePass products carry an
  explicit absence state. An undeclared read is an access error, not an empty
  optional product. Missing required prerequisites fail before invocation.
- Selected targets identify the owner module's eligible invocation contexts,
  held roles where applicable, complete source identities, and effective
  configuration. Model-region identity includes the ordered `variant_chain`;
  perimeter source membership and carrier/anchored provenance remain explicit.
  Non-region invocations must not acquire fabricated model `RegionKey`s.
- Configuration is derived from authoritative resolved inputs and filtered by the
  module's declared keys. Preparation and consumption use the same projection;
  neither performs an independent first-match lookup or last-variant-wins merge.
- The separate routing prerequisite must provide the concrete shared projection
  and verify model, painted, modifier, merged-source, carrier, raft, and anchored
  cases. Its deliverable is the production seam plus behavioral evidence, not a
  hand-maintained target roster or a newly populated but unused index.
- Input access should permit layer/region batching rather than requiring every
  invocation to copy the whole print into guest memory. Input ordering is
  deterministic, using canonical schedule and full-identity order; polygon
  collection position is not an entity identity.

### Private plan interface and lifetime

The semantic interface is small:

```text
During preparation:
  output.put(name, bytes) -> result

During an eligible Layer invocation:
  plan.open(name) -> result<option<piece>>
  piece.len() -> byte length
  piece.read(offset, max_bytes) -> result<bytes>
```

- The host supplies owner identity implicitly. No operation accepts a provider
  module id, searches other owners, or falls back to a shared catalog.
- Names are nonempty UTF-8 strings with exact, case-sensitive matching. They are
  opaque keys, not filesystem paths; no path normalization or geometric scope
  parsing occurs. Every name can be published once per preparation.
- The module owns encoding, schema meaning, compression, grouping, and internal
  indexes. The host has no payload-schema version negotiation or codec registry.
  A new plan format requires module changes, not format-specific host/WIT changes.
- `read` returns at most `max_bytes`, clipped to remaining bytes. An offset equal
  to length is a valid empty read; an offset beyond length is an error. Lengths,
  offsets, conversions, and accounting use checked arithmetic. Reads do not
  advance a shared cursor, so concurrent calls cannot interfere.
- `open` returning no piece is distinct from an unavailable plan. A module may
  intentionally test for an optional private piece; its decoder must report a
  missing required piece or malformed required payload as a fatal module error.
  The host cannot infer semantic coverage from names and must not claim to do so.
- Preparation stages pieces in an invocation-local builder. Returning success
  publishes the entire validated collection and a successful-completion marker.
  Success with an empty collection is a ready no-work plan. An uncalled,
  unfinished, failed, or cancelled preparation never has that marker.
- Failed publication, including a duplicate name, publishes nothing. Contract
  violations poison the invocation: catching a builder error in guest code and
  returning success must not publish a partially accepted plan.
- A required preparation error, trap, missing export, invalid output, or missing
  ready plan aborts the slice with owner and phase diagnostics. Original module
  error details are preserved; failure of this required dependency is explicit
  and does not rely on the existing ordinary-stage fatal-only bug. Cancellation
  uses the pipeline's cancellation outcome and drops staged output.
- Read views and WIT resource handles are call-local. The host retains immutable
  byte storage independently and creates fresh wrappers for each invocation.
  Native dispatch offers equivalent serialized-plan semantics, not an
  algorithm-specific native object shortcut.
- Retain plans for the print, including anchored consumers. Release them after
  completion or abort/cancellation unwinding and in-flight calls finish. There is
  no guest-instance, mutable module object, or unfinished `LayerArena` retained
  for this purpose.
- Track payload bytes and piece-name bytes separately, plus transfer counts/byte
  sizes and diagnostic-projection storage when present. Those accounting totals
  are not a claim about allocator overhead or process peak memory. Initial
  retention has no new quota; transfer/range validation and measured pilot
  evidence remain required.

### Prepared plan visual projections

This extends the existing `visual-debug` request/capture/render path; it does not
add a second visual-debug command or a module drawing export.

**Declaration and selection**

- A module optionally declares named preparation views, such as a view of its
  committed planning geometry. Names belong to that module; the host does not
  hardcode a lightning view or inspect private piece names to discover one.
- Add a structured preparation-tap selector identifying the full module id and
  declared view name. Preserve existing stage-tap requests. Gate the new request
  shape behind an appropriate request-schema revision, derived from the current
  schema when the visual work is authored.
- Validate request syntax and declared owner/view before module execution, then
  resolve real layers and owner eligibility against the committed schedule and
  shared selection. An unknown view, unsupported visualization, inactive owner,
  or unresolved layer fails with a named reason and no successful partial bundle.
- Initial plan taps support model-source, top-down XY views. A standalone final
  G-code file contains no private preparation plan to reconstruct. Front/side
  plan views remain outside the initial projection contract.

**Projection data and publication**

- When a declared view is requested, supply an opt-in projection sink to
  preparation. With no request there is no diagnostic geometry allocation or
  retention by the framework. The sink's optional presence is ordinary data,
  not an optional WIT export.
- The standard typed projection supports points, open polylines, and filled or
  outline polygons with holes, grouped by module-defined diagnostic class names.
  Optional labels identify features. XY geometry uses canonical `Point2` units;
  layer attribution and Z come from the committed schedule. Rendering follows
  `docs/08_coordinate_system.md` and uses existing `Projector` transforms.
- Classes describe diagnostic geometry, not extrusion roles. Deterministic
  display colors, glyphs, and screen strokes distinguish classes and primitive
  kinds; stroke styling does not claim an extrusion width or deposited volume.
- A requested view supplies a whole-print projection snapshot once, with explicit
  layer attribution, so framing and class assignment can be selection-independent.
  The renderer selects layers from that snapshot. Store it once, not one
  whole-print clone per rendered layer.
- Capture the final plan projection. Module authors should derive it from the
  same final plan representation they serialize. Intermediate checkpoints are
  not implicitly part of this view contract.
- Validate projection geometry, finite values where floats are used, layer
  identity, declared class/view references, and unique scene identity. A requested
  view must be explicitly completed even if it contains no geometry. Missing
  output is an error; an explicit empty projection is valid and labeled empty.
- Plan and requested projection publication are atomic. Failed preparation or
  invalid requested projection leaves neither available. Debug capture must not
  change the semantic prepared plan or ordinary Layer output; verify this with
  capture-enabled versus capture-disabled execution.

**Capture and bundle behavior**

- A preparation-only request runs the required whole-print PrePass/preparation
  closure, then reads the committed projection using the existing post-commit
  capture model. It constructs no `LayerArena` merely to view the plan. Requests
  comparing plan and later-stage output additionally execute the required
  selected-layer closure.
- Extend `CapturedIr`/`StageCapture` in
  `crates/slicer-runtime/src/layer_executor.rs` and rendering in
  `crates/slicer-runtime/src/visual_debug_render.rs` with a generic diagnostic
  projection. Do not disguise planned branches as emitted `InfillIR`.
- Use the existing PNG plus `manifest.json` bundle, shared model-wide framing,
  deterministic ordering, and overwrite/fail-closed behavior. Give each entry
  owner module/version, owning Layer stage, `preparation` capture phase, view
  name, projection schema, real layer/Z, class legend, empty status, and the
  typed geometry mirror needed to inspect the pixels numerically.
- Record actual executed preparation owners and lifecycle phase separately from
  ordinary stage/layer execution. Rendered-layer selection must not suggest that
  whole-print preparation only examined those layers. Schema changes preserve
  existing request/manifest compatibility according to the visual-debug contract.
- Images localize geometry differences; independent canonical evidence proves
  lightning correctness. Both belong in migration acceptance.

### Metadata, compatibility, and ownership diagnostics

- Module/DAG inspection describes declared preparation, its permitted inputs and
  private owner relation without instantiating WASM. Runtime instrumentation adds
  actual eligibility, preparation start/completion/failure, ready/no-work status,
  and measured duration when instrumented. Static declarations are not reported
  as executed work.
- Piece metadata includes owner, names, lengths, and accounting. Normal
  diagnostics do not export raw opaque payloads. Visual-debug exports the
  standard diagnostic projection, not the private plan codec.
- Framework-only changes must preserve loading of ordinary pre-existing guests
  that satisfy their original stage contract. A new preparation package must not
  by itself make unrelated guests WIT-stale. Changes to the routing prerequisite
  or later shared-contract retirement have their own explicit compatibility
  inventory and acceptance.
- Lightning retirement is direct after its gate: remove the producer, slot,
  schema, SDK accessor, host marshalling, and shared WIT accessor in the same
  migration. Inventory affected import/type identities and apply necessary
  contract-version/binding changes. Rebuild affected guests and verify named
  incompatibility errors; no legacy shim or grace period is part of this plan.

## Workstreams and packet-generation gates

Use topic-scoped packet naming from the current repository workflow. These are
dependency labels, not reserved packet numbers.

| Workstream | Deliverable | Blocking edges / completion |
|---|---|---|
| Routing/configuration prerequisite | Shared full-identity selection/configuration projection and targeted delivery fixes, including native/WASM tests | Separate work by Q14; blocks production preparation integration and its acceptance |
| Capability pilot | Real same-artifact preparation + Layer dispatch, fresh resource wrappers, immutable named-piece transport, SDK/native adapter example, ordinary-guest compatibility and measured transfer/retention evidence | May proceed independently of routing repair using a controlled fixture; blocks finalization of framework bindings and SDK authoring |
| Framework transport and integration | Manifest validation, private storage, runner adapters, activation, errors, declaration-gated whole-print input views, metadata and lifecycle diagnostics | Requires successful pilot and the routing prerequisite for integration closure |
| Plan visual-debug integration | Optional declared typed projections, atomic diagnostic snapshots, generic XY rendering, request/manifest evolution, truthful closure reporting | Requires framework capture seam; required before framework closure by Q18 |
| Framework acceptance | All generic behavioral witnesses below, docs/ADR alignment, relevant build/check gates | Independent completion allowed by Q13; does not close lightning migration |
| Lightning geometry/portability gate | Reproducible canonical planning-domain/grounding witness and portable module-owned kernel proof; concrete migration design | May research alongside framework work; failed or inconclusive proof blocks migration and returns for design review |
| Lightning migration and direct retirement | Module-owned preparation/decoder, declared visual projection, per-region effective config, canonical-correct output, deletion of old host contract | Requires framework acceptance plus successful geometry/portability gate; closes only with end-to-end migration evidence |

The source plan is sufficient to generate prerequisite, pilot, framework, visual,
and explicitly scoped feasibility packets after approval. **Do not generate an
implementation-ready lightning replacement packet from the current geometry
hypothesis.** First record the gate's verified input strategy, canonical
reference provenance, parameter/grouping policy, and supported configuration
coverage in this source plan. If either pilot reveals a need to change the
agreed interface or arena model, stop the dependent work and obtain a design
decision rather than introducing a workaround.

### Required acceptance witnesses

Tests follow `docs/22_test_quality.md`; each witness must exercise production
selection/dispatch or the actual public transport seam and assert observable
values, not only success. Proposed new test names are assigned by the packets;
the scenarios below define what they must falsify.

**Routing prerequisite**

- Distinct painted variants of the same object/base-region with different
  effective settings reach preparation and consumption distinctly. Permuting
  input region order cannot select a different variant's configuration. This
  names the root cause: loss of `variant_chain` in a delivery-map key.
- Modifier children, merged perimeter sources, and multiple held roles are
  attributed correctly. A module selected only on a region or layer is not
  replaced by the global default or a short-name-only predicate.
- Support carriers with no corresponding slice identity, raft invocations, and
  anchored invocations are represented and selected through production rules.
  Missing optional support products have an explicit tested outcome. Do not
  declare an unverified target category covered by a vacuous empty collection.

**Pilot and framework**

- A real guest prepares known named data, its preparation instance/store is
  discarded, and fresh Layer calls read different ranges and produce independently
  expected output. Repeat through the native adapter with equivalent inputs.
- An unrelated owner using the same piece name cannot observe the first owner's
  bytes. Missing owner-ready state fails; an explicitly ready empty plan succeeds
  as no-work. Missing optional piece and missing required piece are distinguishable.
- Duplicate name, invalid range, undeclared input, failed/trapped preparation,
  invalid declaration/export, and poisoned-output cases fail at the intended
  seam without publishing partial state. Module-returned failure details survive.
- Selecting an external override uses its preparation and its consumer together.
  An unused prepared module is neither prepared nor dispatched; a module selected
  only through a non-default region is prepared. No test injects a ready plan to
  claim activation coverage.
- Concurrent Layer reads are stable and print isolation prevents cross-print
  reuse. Normal, failure, and cancellation paths release retained storage after
  consumers finish. Layer-arena execution traces still prove run-to-completion.
- Derive module-backed Layer-stage coverage from the schema authority. Compile
  prepared/plain shapes for that surface; execute representative real adapters
  with distinct input families, including a non-infill prepared module. A
  compile witness proves linking only, not dispatch behavior.
- A pre-existing ordinary guest loads through the new framework host. Artifact
  freshness distinguishes a preparation-contract change from an unrelated stage
  package; use checker exit status rather than absence of a `STALE` message.
- Measure payload/name retention, transfers, and representative whole-print
  preparation versus layer-read costs. Clearly distinguish measured values from
  accounting totals and any unmeasured allocator/process overhead.

**Plan visual-debug**

- A prepared module emits known points, polylines, and polygons with a hole into
  a requested view; assert typed coordinates, scene/class identity, and rendered
  placement. Use shared framing with an ordinary stage capture.
- The module emits the same semantic plan and ordinary stage output with capture
  enabled and disabled. No diagnostic projection is retained when unrequested.
- Preparation-only capture runs the whole-print preparation and no Layer arenas;
  a selected-layer render records truthful execution versus render selection.
- Unknown owner/view, inactive owner, invalid layer, undeclared projection,
  missing requested scene, and invalid geometry fail without a successful
  partial bundle. Explicit empty scenes are successful and clearly labeled.
- Rendered-layer subsets preserve full-plan framing and class assignment.
  Snapshot storage is shared once across rendered layers, not cloned wholesale
  per image. Existing request/schema behaviors remain covered.
- Lightning's migration view shows relevant planned geometry and its relation to
  later emitted infill. The framework witness uses generic diagnostic primitives
  and requires no lightning-specific renderer arm.

**Lightning gate and migration**

- Establish an independent, reproducible reference for canonical planning-domain
  construction and its relation to final fill surfaces, including temporary
  anchor adjustments. Validate the comparator against a deliberately wrong
  planning domain. A visual resemblance or a self-recorded current-host baseline
  is not this oracle.
- Verify tree topology/grounding and emitted geometry across the supported wall
  strategies, holes, changing island topology, region/paint/modifier selection,
  and effective config changes. State the fixture's expected physical/canonical
  relationship before choosing numerical tolerances.
- Verify preservation of shell/internal-solid/internal-bridge inputs through
  paint reconstruction, and guest exposure of every field the algorithm consumes.
- Build and execute the portable preparation kernel through WASM and native
  adapters. A source grep showing no host-only imports is not portability proof.
- Slice through real module activation, preparation, Layer consumption, linking,
  and final output. The existing sampler test that hand-injects tree segments is
  insufficient. Assert correct module/region ownership and meaningful nonempty
  output where expected.
- After migration, verify direct retirement of the host producer and typed
  contract plus the intended compatibility failure for affected old guests.

### Implementation verification discipline

Each generated packet must name its narrow runnable test targets and required
features after inspecting the applicable Cargo manifests. Use the repository's
guest-freshness gates and tee all Cargo test output to `target/test-output.log`.
WIT changes require building test targets; check/clippy gates use `--all-targets`.
Run the literal and test-quality gates required by `AGENTS.md`. The workspace
test suite is reserved for authorized packet-close acceptance after narrower
verification passes, via the enforced `cargo xtask test` entry point. This design
interview has not run these implementation gates.

## Verified architectural anchors

- `docs/01_system_architecture.md`, **PrePass Stage Order**, distinguishes the
  scheduler's validation order from runtime execution order. Shell classification
  and paint segmentation already enrich the committed whole-print slice before
  late planner dispatch. Preparation should build on those products.
- `docs/05_module_sdk.md`, **Module State Lifecycle**, specifies reconstruction
  through `from_config` for each ordinary stage call. Prepared data must have an
  explicit lifetime independent of those module values.
- ADR-0045 (`docs/adr/0045-per-stage-versioned-interfaces-over-monolithic-tier-worlds.md`)
  requires independently versioned per-stage packages and declared typed
  instantiation. A preparation capability needs an explicit extension to that
  decision, including host-owned resource identity and compatibility behavior.
- ADR-0056 (`docs/adr/0056-integrated-modules-native-dispatch.md`) requires one
  module ingestion/selection model with equivalent native and WASM dispatch.
- `slicer_module` and `generate_slicer_module_impl`
  (`crates/slicer-macros/src/lib.rs`) enforce and generate the current single
  scheduled-stage surface. `SlicerModuleSchema`
  (`crates/slicer-schema/src/lib.rs`) describes that export surface.
- `NativeStageEntry` (`crates/slicer-sdk/src/native.rs`) carries the current
  ordinary dispatch entry; `LoadedModule`
  (`crates/slicer-scheduler/src/manifest.rs`) has no preparation declaration.
- `PrepassStageInput` (`crates/slicer-wasm-host/src/binding.rs`) exposes committed
  whole-print slices, region mapping, and selected support products to the runner.
  It does not currently carry `SurfaceClassificationIR`; host availability is
  distinct from guest exposure.
- `execute_prepass_after_region_map` (`crates/slicer-runtime/src/prepass.rs`)
  currently gates lightning generation with the global default
  `sparse_fill_holder == "lightning-infill"`. The replacement must derive
  activation from effective selection rather than a lightning-name special case.

## Correctness questions requiring evidence

### Visual debugging of private plans — scope agreed

The user asked whether `visual-debug` for plans belongs in this effort after Q17
and selected its inclusion in Q18. The extension is an opt-in, module-owned visual
projection of a prepared plan into standard diagnostic geometry. The host renders the projection
without decoding the private plan format. Module authors can expose branches,
outlines, or grounding markers while retaining ownership of the actual payload.

`docs/19_visual_debug.md`, **Support-family visual inspection**, already describes
comparing a support plan with later `Layer::Support` output. Its **Tap Classes And
Execution Closure** section distinguishes whole-print PrePass captures from
selected-layer arena execution. These are precedents, not evidence that generic
private-plan visualization currently exists.

The extension must preserve versioned requests, deterministic capture/manifest
output, shared framing, named rejection of unsupported views, and truthful
execution-closure reporting. A preparation-only render needs whole-print
preparation and then selected-layer visualization; it must not create unfinished
Layer arenas. A visual capture is diagnostic evidence, not a canonical-parity
oracle. Q21 settles capture timing: preparation supplies an opt-in diagnostic
snapshot which becomes visible only with the successful plan commit. It is
captured post-commit, matching other PrePass taps. Q20 limits initial views to XY.
The consolidated contract above defines the diagnostic primitives and structured
owner/view selector; the visual packet must encode those in the canonical schema
and prove compatibility. The generic mechanism is required for framework closure;
lightning's projection is required when its migration closes.

### Selection and configuration must agree with consumption

Preparation targets describe selected work and its identity, not a prediction of
the final geometry emitted by intervening Layer stages. Target projection must
cover the ordinary stage's actual selection semantics, including merged perimeter
sources and any support-carrier or anchored invocation that can reach that module.
The separate routing prerequisite must deliver the concrete common target view
against the semantic requirements above; framework integration is blocked on its
acceptance rather than guessing at that view.

Source inspection found a delivery gap that must not become the new contract:
`WasmRuntimeDispatcher::run_stage`
(`crates/slicer-wasm-host/src/dispatch.rs`) resolves a region's configuration using
the complete `RegionKey`, then stores the fields in `config_fields_per_region`
under only `(object_id, region_id)`. Distinct painted variants can overwrite the
same bucket. Its held-claim lookup also ignores `variant_chain`. A shared
preparation/consumption projection must preserve the intended region identity and
configuration contract; copying a last-variant-wins artifact is not a correctness
criterion. Q14 places the required routing/configuration repair in a separate
prerequisite workstream. Its acceptance must establish full-identity delivery and
expose a reusable selection/configuration projection before framework integration
closes.

`support_carrier_regions` (`crates/slicer-wasm-host/src/dispatch.rs`) tests whether
an identity is present in the slice, not whether its polygons are empty. Carriers
can therefore be derived after the support plan commits without predicting later
polygon changes. `perimeter_source_regions`
(`crates/slicer-wasm-host/src/marshal/mod.rs`) merges modifier children back into
base sources using the matching variant chain. These existing semantics should
be reused rather than reimplemented independently for preparation.

### Private piece semantics

Q8 and Q10 place plan addressing inside the module. Host validation can establish
owner access, unique piece names, valid byte ranges, resource lifetime, and a
successful publication. It cannot infer required geometric coverage from opaque
piece names or payloads. The owner module must validate its required pieces and
decode its own format; a missing required piece cannot silently become a valid
empty geometry result.

### Preparation failure versus successful no-work

Q9 chooses preparation as a required dependency. A Layer module must not silently
run with a missing plan after preparation failure. The contract must preserve a
successful no-work outcome separately from missing/failed preparation. The
consolidated contract records ready status separately from collection contents.

`docs/04_host_scheduler.md`, **Error Handling Policy**, specifies degraded
continuation for ordinary non-fatal module errors, while documenting the current
fatal-only dispatch limitation. `WasmRuntimeDispatcher`'s runner implementations
(`crates/slicer-wasm-host/src/dispatch.rs`) also map native entry failures to
phase-specific fatal errors. The new preparation prerequisite must have explicit
error semantics rather than relying on that existing limitation or claiming it
has already been fixed. The broader ordinary-stage error-policy repair is not an
implicit consequence of this design decision.

### Lightning planning geometry

Late PrePass contains useful shell, bridge, paint, and region information. Actual
wall-inset `sparse_infill_area` is established later by
`sync_perimeter_infill_areas_into_slice`
(`crates/slicer-runtime/src/region_partition.rs`). The current module-owned
`generate_lightning_trees`
(`modules/core-modules/lightning-infill/src/kernel/mod.rs`) uses region polygons
and print-wide configuration; that is an implementation limitation, not a
complete definition of available PrePass information.

Planning from PrePass geometry and subsequently applying/clipping against the
current fill area is a candidate design. Its correctness has not been established
by a runtime or canonical comparison. Packet acceptance must distinguish generic
transport correctness from lightning algorithm/input fidelity.

Direct inspection of canonical `Generator::generateInitialInternalOverhangs` and
`Generator::generateTrees` (`src/libslic3r/Fill/Lightning/Generator.cpp`) shows that
they collect `stInternal` and `stInternalVoid` fill surfaces across the object's
regions. `PrintObject::bridge_over_infill` (`src/libslic3r/PrintObject.cpp`)
temporarily expands solid anchor areas into sparse areas, builds the lightning
generator from the modified surfaces, then restores the original surfaces.
`Filler::_fill_surface_single` (`src/libslic3r/Fill/FillLightning.cpp`) later
samples and clips using its supplied fill expolygon. Therefore acceptance must
verify the canonical relationship between planning domains and final fill domains;
requiring them to be literally identical would itself misstate canonical behavior.
Conversely, final clipping alone is not evidence that different planning domains
preserve equivalent tree topology or grounding.

The local canonical checkout used for this source inspection is
`D:/slicerProject/pinch_n_print_cli_2/OrcaSlicerDocumented/`. This is a local source
location, not a portable fixture dependency; implementation must establish a
reproducible oracle with canonical file/function provenance rather than requiring
that machine-specific path.

The pre-migration host driver (since deleted by packet 08) grouped by
`(object_id, region_id)` and paired islands across layers by polygon-vector
position.
Canonical `generateTrees` collects all eligible outlines for a layer instead.
The 2026-10-25 fidelity pass removed the positional pairing: the module-owned
`generate_lightning_trees` now groups by region identity only and flattens every
`stInternal`/`stInternalVoid` expolygon's contour and holes into one ring set per
layer. Cross-region grouping remains a PnP ownership choice (the plan is
per-region), not a canonical claim.

The pre-migration host lightning module was hidden behind `host-algos` in
`crates/slicer-core/src/algos/mod.rs`; that feature enables `rayon` and
`boostvoronoi` in `crates/slicer-core/Cargo.toml`. The lightning files directly use
polygon operations, geometry helpers, and IR types. A module-owned portable
kernel is plausible, but has not been compiled for WASM in this investigation;
the extraction must not drag unrelated host-algorithm features into the guest.

Earlier source investigation also identified incomplete preservation of
`internal_solid_fill` and `internal_bridge_areas` during paint-region
reconstruction (`crates/slicer-core/src/algos/paint_segmentation/mod.rs`). The
eventual migration plan must verify and resolve the relevant preservation gap.

### Executable capability proof

An earlier temporary WIT encode/decode probe demonstrated representation of opaque
bytes and a read-only host resource. It did not demonstrate a working combined
preparation-plus-Layer artifact, shared resource identities during real host
instantiation, or runtime/memory performance.

For the chosen one-artifact design, the first implementation gate is an
executable witness that prepares data, discards the preparation instance, and
consumes the saved bytes from fresh ordinary Layer invocations. Its required
contract and native/WASM coverage are specified above; execution remains a gate,
not evidence already obtained by this interview.

## Completion status

This document is a packet-generation input. The criteria below were satisfied as
of the Q23 approval:

- [x] Every design-tree branch is resolved with a decision or an explicit
  executable feasibility gate and a specified consequence of failure.
- [x] The public interface, inputs, ownership, ordering, errors, configuration,
  compatibility, and access rules are defined precisely enough to implement
  without another design interview.
- [x] Migration and retirement work for the lightning-specific host path is
  defined.
- [x] Acceptance witnesses cover effective region selection, private access,
  fresh-instance consumption, native/WASM behavior, and lightning correctness.
  Transport tests are explicitly excluded as algorithm-parity evidence.
- [x] Consequential architectural decisions are recorded in ADR-0066; glossary
  terms were added to `CONTEXT.md`.
- [x] The user confirmed the complete design (interview Q23).

## Packet Queue

| # | packet slug | goal (one sentence) | task ids | depends on | status | packet dir |
|---|-------------|---------------------|----------|------------|--------|------------|
| 01 | shared-selection-prerequisite | Repair full-identity variant delivery and provide the shared selection/configuration projection for preparation and ordinary invocations, including non-region work. | TASK-572 | - | generated | docs/spec_packets/_OLD/layer-module-preparation_01_shared-selection-prerequisite.md |
| 02 | preparation-capability-pilot | Prove the same-artifact preparation capability end to end: combined exports, resource/import composition, fresh-instance named-piece reads, native parity, ordinary-guest compatibility, and measured retention/transfer costs. | TASK-573 | - | generated | docs/spec_packets/_OLD/layer-module-preparation_02_preparation-capability-pilot.md |
| 03 | preparation-contract-transport | Add and validate preparation declarations and matching SDK, macro, native, and WASM adapters; implement owner-private immutable named-piece transport with bounded reads, atomic publication, explicit ready/no-work state, and print-scoped storage. | TASK-574 | #2 | generated | docs/spec_packets/_OLD/layer-module-preparation_03_preparation-contract-transport.md |
| 04 | whole-print-input-views | Expose declaration-gated typed whole-print PrePass read views and selected-target/configuration data through the shared projection. | TASK-574 | #1, #3 | generated | docs/spec_packets/_OLD/layer-module-preparation_04_whole-print-input-views.md |
| 05 | preparation-runtime-lifecycle | Integrate eligibility, late-PrePass execution before Layer calls, failure/cancellation handling, storage release, and truthful runtime lifecycle diagnostics. | TASK-574 | #3, #4 | implemented | docs/spec_packets/_OLD/layer-module-preparation_05_preparation-runtime-lifecycle.md |
| 06 | preparation-plan-visuals | Publish validated optional XY diagnostic projections atomically with prepared plans, then capture and render them through the existing visual-debug request and bundle path with truthful execution metadata. | TASK-575 | #5 | generated | docs/spec_packets/_OLD/layer-module-preparation_06_preparation-plan-visuals.md |
| 07 | lightning-geometry-portability-gate | Establish the reproducible canonical planning-domain/input oracle and verify the module-owned kernel through native and WASM adapters; record both outcomes in this source plan. | TASK-576 | - | implemented | docs/spec_packets/_OLD/layer-module-preparation_07_lightning-geometry-portability-gate.md (Gate A); docs/spec_packets/_OLD/layer-module-preparation_09_lightning-kernel-portability.md (Gate B) |
| 08 | lightning-migration | Migrate lightning to module-owned preparation and directly retire the host producer, `LightningTreeIR`, and `lightning-tree-segments` accessor. | TASK-577 | #5, #6 | implemented (re-scoped 2026-10-20; closed 2026-10-23) | docs/spec_packets/_OLD/layer-module-preparation_08_lightning-migration.md |

**Row 08 re-scope (2026-10-20).** Row 08 previously required "complete generic
framework acceptance and both verified outcomes recorded in this plan" before any
production edit. That conjunction is withdrawn because it was unsatisfiable and
because it tested a property row 08 does not claim: rows 07 and 09 decide whether
a *reconstructed* planning domain reproduces canonical geometry, while row 08
moves existing planning ownership into the consuming artifact without changing
what it computes. Row 08's correctness criterion is therefore **recorded
behavioural equivalence**: a baseline of the live host producer's plan and final
segments is captured and committed before deletion, and native plus fresh-WASM
preparations must reproduce it exactly (full key identity including ordered
`variant_chain`, edge multiplicity, per-caller segment multisets). Deletion of the
legacy contract is gated on that comparison passing. Equivalence preserves current
behaviour — including any existing deviation from canonical — so it is not a
parity result and does not change the recorded Gate A `fail` or the unexecuted
Gate B. Prerequisite rows 01–06 are `implemented` in the tree: each packet's own
`packet.spec.md` carries `status: implemented`, which is the authority for an
implementation status; the queue's `status` column above records *generation*
status (row 05 carries a mixed value) and is not the implementation ledger. The
governing decision record is
[ADR-0074](../../adr/0074-lightning-migration-on-recorded-equivalence.md), whose
registered deviations are `D-LMP08-ADR-0066-RETIREMENT-PRECONDITION` and
`D-LMP08-ADR-0029-HOST-OWNERSHIP`; re-derive both at use.

The merged rows retain their internal acceptance sub-gates: row 01 covers both
variant-chain delivery and the shared projection, retaining the routing witnesses
for painted variants, modifier children, merged perimeter sources, carriers, raft,
and anchored invocations; row 03 keeps declaration/adapter proofs distinct from
storage/transport proofs; row 06 retains projection-publication and visual-debug
request, capture, rendering, bundle, and truthful-metadata witnesses; and row 07
separately verifies canonical input fidelity and native/WASM portability. By explicit
approval, row 07 is split into packet 07 (canonical input fidelity, Gate A) and packet
09 (native/WASM portability, Gate B); the split does not waive either sub-gate. Merging
rows does not waive these sub-gates. Generic framework acceptance is realized
through rows 01–06 and may complete independently of lightning migration.

Row 08 is therefore **not** held behind those sub-gates. Its own criterion is
recorded behavioural equivalence to the live producer, captured before removal;
the feasibility gates are row 07's and row 09's outcomes, they remain recorded
exactly as they stand (Gate A `fail`, Gate B unexecuted), and they neither gate
nor are improved by row 08. The delivered ownership move reproduces the recorded
pre-migration producer through native and fresh-WASM preparation; AC-2/AC-3 passed
before deletion, and the nine migration acceptance criteria are green. This is
recorded equivalence, not canonical parity or resolution of Gate A/B. Failed
equivalence still returns the migration for a design decision; approximate
geometry is not a fallback. The queue above records generation status, not
implementation acceptance. The row-08 packet remains `draft` pending explicit
finalization approval.
**Status correction (2026-10-25):** the row-08 packet is `implemented` and was closed 2026-10-23; the preceding sentence is superseded.

## Lightning geometry/portability gate outcomes

Gate A executed against the five Classic families recorded in
`crates/slicer-wasm-host/tests/fixtures/lightning_gate/manifest.json`. Its aggregate
verdict is **fail**. The validated record is `target/lightning-oracle/outcome.json`,
written and re-read strictly by `lightning_oracle_tdd::outcome_records_gate_a`
(`crates/slicer-wasm-host/tests/integration/lightning_oracle_tdd.rs`); it carries
`gate: "A"`, `executed: true`, the per-case statuses, the fixture/provenance hashes,
the observed command exits, and the named blockers. `migration_eligible` is `false`.

### Gate A record — five Classic families

| case_id | status | named finding |
| --- | --- | --- |
| `anchor_bridge_classic` | inconclusive | `policies` unavailable; 0 mismatches |
| `pooled_regions_classic` | fail | 2 mismatches, both `planning_layers.boundary_provenance` on the `g1` Internal seam edge at x=0 |
| `hole_void_classic` | inconclusive | `policies` unavailable; 0 mismatches |
| `island_split_merge_classic` | inconclusive | `policies` unavailable; 0 mismatches; the `bottom_bridge` surface and its geometry/provenance match |
| `paint_modifier_config_classic` | fail | 4 named mismatches: the same seam-contributor multiplicity on three `g1` Internal edges (the x=80000 edge plus two region-1 ring-0 edges), plus a truncated boundary summary of 10 contributor differences / 0 unmatched recorded edges |

No case has a domain, parameter, scalar-source, source-catalog, operation-lineage,
population, or identity mismatch. `fail` therefore means the boundary provenance
disagrees and nothing else.

**Headline finding — cross-region seam-contributor multiplicity.** On the
`pooled_regions_classic` `g1` Internal seam edge from `(0, -82125)` to `(0, 82125)`
the recording carries exactly one contributor, `overlap(o0_l1_r0_s0 ring 0 seg 1)`,
while the construction derives two — it adds `overlap(o0_l1_r1_s0 ring 0 seg 3)`.
The reverse-directed edge at x=0 shows the same asymmetry (recorded
`o0_l1_r1_s0 ring 0 seg 3`, derived both that and `o0_l1_r0_s0 ring 0 seg 1`). The
construction attributes a seam edge to the ring geometry on both sides of the
boundary; the canonical capture attributes it to one. `paint_modifier_config_classic`
reproduces the pattern on three `g1` Internal edges: the x=80000 edge (recorded
`o0_l1_r0_s0 ring 0 seg 1`, derived additionally `o0_l1_r2_s0 ring 0 seg 3`) and the
two region-1 ring-0 edges at x=±40000, each gaining one contributor. This is a
provenance-multiplicity defect, not a geometry defect: no coordinate, domain, or
operation-lineage value mismatched in any case.

### `policies` unavailability

`reference.policies` is `null` in every case because a complete `FillPolicyInput`
per region occurrence is not transcribable from the capture:

- `bridge_angle_rad` is recorded by none of the seven capture artifacts.
- `is_bridge` is not recorded for an occurrence; `callers.jsonl` records only the
  dispatch `surface_type`, with one `internal_bridge` dispatch per case.
- `fixed_angle` exists only per dispatch and can disagree inside a single
  occurrence (true for top/bottom dispatches, false for internal/solid).

Per-case occurrence counts and recorded coverage:

| case_id | occurrences | `internal_bridge` dispatches | `fixed_angle` disagrees inside |
| --- | --- | --- | --- |
| `anchor_bridge_classic` | 8 | 1 | 1 |
| `pooled_regions_classic` | 14 | 1 | 0 |
| `hole_void_classic` | 7 | 1 | 0 |
| `island_split_merge_classic` | 7 | 1 | 1 |
| `paint_modifier_config_classic` | 21 | 1 | 0 |

Recorded per-dispatch resolved angles exist for 2/8, 1/14, 1/7, 1/7 and 3/21
occurrences (sparse lightning), 8/8, 6/14, 6/7, 6/7 and 6/21 (solid surfaces), and
3/8, 2/14, 2/7, 2/7 and 2/21 (top/bottom). `bridge_angle_rad`, `is_bridge` and
`fixed_angle` are therefore not comparable from recorded evidence, and no default or
approximation repairs the case.

### Discriminator evidence (`anchor_bridge` classic)

The faithful snapshot replay matches the independently recorded production graph
exactly: 27 nodes / 16 edges / 11 roots for both, `faithful_matches_production = true`,
`snapshot_unchanged = true`. The wrong `final_domain_only` replay produces 67 nodes /
43 edges / 24 roots, `topology_differs = true`, and an aligned per-layer
symmetric-difference area of 142.55912927276 mm² (canonical mm², pinned in
`lightning_oracle_support::ANCHOR_BRIDGE_SYMMETRIC_DIFFERENCE_MM2`). The area is the
sum of per-layer aligned differences; a cross-layer flat union measured 0.0 and is
not the metric the recorder writes.

### Fixture identity

Read from `crates/slicer-wasm-host/tests/fixtures/lightning_gate/manifest.json` and
`target/lightning-oracle/outcome.json`:

- `canonical_revision`: `3e1daccd7c567a0a3d2b5721841d30845f21307e`, with
  `canonical_build_dirty: true` recorded at capture time.
- `recorder_patch_sha256`: `bb3e5b81eb80893cb6b26204ac610daf9e71c49ecae9ade05db15c1b3ab6dcfb`
  (`recorder_patch_applied: true`).
- `manifest_recorded_sha256`: `235ca8773652e787087698194c8b7cd70ca074ce4db5bd911b8b0ec203a33312`;
  `manifest_sha256`: `6b945314f5a13814844ab5e84f9f9ee959d373e4d21c1273370ed605a53f01cb`;
  `inputs_sha256`: `4d9d78c2c368fe24a6cfac7b61c8ba53f3bfa14816f935c4ad770a198579d021`;
  `canonical_sha256`: `0da75841d30b42ec0b69a1753c62c48ad5831c8aca786b8cc9da03dc88612a17`.
- `a_source_sha256` per case:
  - `anchor_bridge_classic`: `bc8bb51c984db4e29e16dd3e135a1ade5588c765ca2076a1014e78850bc0afcf`
  - `pooled_regions_classic`: `328c4e4cdd8aba954114f60b1022735ccf7a72915d7b1090926095ba87952e73`
  - `hole_void_classic`: `a0f3b2bd2cd0765cf4ac8e1db64cb6eac5d48a253a630d0ecfb5f7cff534d6f3`
  - `island_split_merge_classic`: `0c6a11855d020ce76a7e947581e5fcd2dd4fa880142478103574e81dbb9a2867`
  - `paint_modifier_config_classic`: `6a80a3554fce3cb6411a15b7912fe29b3d09c2e3f4de766dee1e22e2ea57bf17`

### Observed commands

Recorded in `target/lightning-oracle/outcome.json` under `commands` (the four
siblings ran as child processes with observed exits; this test cannot observe its own
exit in-process and records `exit_reason` instead):

| command filter | exit | observed by |
| --- | --- | --- |
| `lightning_oracle_tdd::fixture_provenance` | 0 | child process of the integration test binary |
| `lightning_oracle_tdd::gate_a_decision` | 0 | child process of the integration test binary |
| `lightning_oracle_tdd::wrong_domain_is_rejected` | 0 | child process of the integration test binary |
| `lightning_oracle_tdd::source_only_projection_is_isolated` | 0 | child process of the integration test binary |
| `lightning_oracle_tdd::outcome_records_gate_a` | null | in-process (own exit unobservable) |

Each row's `command` is the argv actually spawned —
`<test-binary> <filter> --exact --nocapture` — not a Cargo invocation; the equivalent
`cargo test` reproduction line is recorded separately in `equivalent` and was never
spawned. `executed: true` is derived from these observations (every observed child
exited `0`; the still-running self-invocation keeps `exit: null` with its named
`exit_reason`), not asserted.

### Migration status

Migration remains blocked: `migration_eligible` is `false`, and the A record names
`MIGRATION_BLOCKED_GATE_A` (the non-pass statuses above), `MIGRATION_BLOCKED_GATE_B`
(Gate B — the same owned kernel through native and WASM adapters — has not executed;
`layer-module-preparation_09_lightning-kernel-portability`), and
`MIGRATION_BLOCKED_FRAMEWORK` (ADR-0066: no layer-preparation migration before the
canonical strategy and portability proof complete). Gate A alone never permits
a strategy migration, so `migration_eligible` remains `false` for that question.
The 2026-10-20 ADR-0066/0029 amendments separate it from an ownership move:
relocating the existing planner unchanged is authorized by recorded behavioural
equivalence to the live producer, which is what row 08 now does. The gate outcomes
above are unchanged by that amendment and are neither re-run nor re-interpreted
here.

### Evidence durability and gate coverage

The recorder capture the fixtures were published from is a disposable build artefact
under `target/`. A minimal provenance snapshot is therefore kept outside it, at
`.local-artifacts/lightning-gate-gate-a/` (gitignored): the capture manifest, the
filament/machine settings, and the five families' `source`/`planning`/`domains`/
`provenance`/`replay`/`callers`/`clips`/`grounding`/`operations` records. Re-publish
with `python -B tools/lightning_gate/record.py --publish-fixtures --capture
.local-artifacts/lightning-gate-gate-a --outputdir <dir>`; the output is byte-identical
to the checked-in fixtures. This does not replace the recorder patch, which remains the
authority for how the capture was produced.

Two coverage limits are recorded rather than waived. First, `cargo xtask
check-literals` and `cargo xtask check-test-quality` walk `crates/*/{src,tests,benches}`
and `modules/core-modules/<module>/tests`, so they do not reach the excluded kernel's
inline `src/` tests; that crate is covered instead by `cargo clippy --workspace
--all-targets -- -D warnings` and by the explicit `cargo test --manifest-path
modules/core-modules/lightning-infill/feasibility-kernel/Cargo.toml` gate in
`packet.spec.md`. Second, `reference.policies` is `null` in all five cases, so the
independent comparator's policy *population* branch is exercised but its field-by-field
branch is exercised only by the synthetic single-field mutation control inside AC-4.
Packet `layer-module-preparation_09_lightning-kernel-portability` must re-exercise both
before it relies on this derivation.

### Gate B record — five Classic families

Gate B's aggregate verdict is **fail**, with `executed: true` and
`build_guests_check_exit: 0`. This is a measured comparison result, not a skip.
`target/lightning-portability/outcome.json`, written by
`lightning_portability_support::write_outcome`
(`crates/slicer-wasm-host/tests/integration/lightning_portability_support.rs`),
records the four included kernel paths and their per-file SHA-256 hashes, the guest
artifact hash, native/WASM counts, per-case planned and clipped statuses, observed
commands/exits and log hashes, non-comparable populations, and migration blockers.

Counts below are nodes / edges / roots; native and WASM match each other, but every
case's planned comparison fails against the canonical replay:

AC-1 transports and validates every recorded planning layer, including
`anchor_bridge_classic`'s empty layer 2 (zero internal domains, two temporary
anchors), with unchanged provenance; the per-case node/edge/root counts are
aggregates over those layers.

Contract correction: the outline horizon is the highest recorded planning layer,
justified by the checked canonical-node layer invariant in
`planned_graph_native_and_wasm`
(`crates/slicer-wasm-host/tests/integration/lightning_portability_tdd.rs`), which
requires every canonical node to occupy a recorded planning layer and none above
that horizon; the design's replay-horizon wording cannot be satisfied by the
declared `plan_lightning(&KernelInput)` signature with an empty `layers` arm.

| case_id | planned status | native | WASM | canonical | recorded clipped fill count |
| --- | --- | --- | --- | --- | --- |
| `anchor_bridge_classic` | fail | 34 / 17 / 17 | 34 / 17 / 17 | 27 / 16 / 11 | 13 |
| `pooled_regions_classic` | fail | 52 / 26 / 26 | 52 / 26 / 26 | 46 / 32 / 14 | 2 |
| `hole_void_classic` | fail | 54 / 27 / 27 | 54 / 27 / 27 | 41 / 27 / 14 | 2 |
| `island_split_merge_classic` | fail | 44 / 22 / 22 | 44 / 22 / 22 | 41 / 25 / 16 | 4 |
| `paint_modifier_config_classic` | fail | 72 / 36 / 36 | 72 / 36 / 36 | 48 / 30 / 18 | 6 |

These are the counts recorded by the packet-09 run, before the 2026-10-25
fidelity pass. That run's first difference for every case and both arms was
`missing/reversed/disconnected node (point,parent point,root point,is_root) entry 0`,
and its kernel graphs were structurally shallower: every non-root node was a
single-level child of a root, whereas the canonical replay has multi-level chains.
Those observations are historical; the current measurements are recorded below.

### Gate B fidelity re-run — 2026-10-25

The seeding model was corrected (`Generator::generateInitialInternalOverhangs`
now walks top-down and `generateTrees` seeds before propagating), and the
following canonical behaviours replaced earlier approximations:

- the Gate B adapter consumes the recorded `stInternal`/`stInternalVoid` fill
  surfaces, and every expolygon's contour and holes are flattened into one flat
  ring set per region and layer. Production preparation cannot see
  `region_partition`'s committed `sparse_infill_area` because preparation runs
  before per-layer execution; it derives a planning domain from prepass
  `infill_areas` minus the already-classified bridge/top/bottom/internal-solid
  areas, and uses a committed `sparse_infill_area` verbatim when one is present.
  Wall-inset geometry is still unavailable at the preparation seam;
- islands are no longer paired positionally across layers;
- `Layer::getBestGroundingLocation` uses the canonical boundary-distance gate,
  square search box, inclusion test and cell tie-break, and
  `reconnectRoots` has the bounded-last-grounding branch;
- `Node::convertToPolylines` selects the continuation child with the
  root-seeded `mt19937_64` draw.

All five cases still measure **fail**, and the first mismatch remains
`entry 0`. The measured counts are now:

| case_id | planned status | native | WASM | canonical |
| --- | --- | --- | --- | --- |
| `anchor_bridge_classic` | fail | 28 / 17 / 11 | 28 / 17 / 11 | 27 / 16 / 11 |
| `pooled_regions_classic` | fail | 46 / 31 / 15 | 46 / 31 / 15 | 46 / 32 / 14 |
| `hole_void_classic` | fail | 37 / 24 / 13 | 37 / 24 / 13 | 41 / 27 / 14 |
| `island_split_merge_classic` | fail | 37 / 23 / 14 | 37 / 23 / 14 | 41 / 25 / 16 |
| `paint_modifier_config_classic` | fail | 58 / 35 / 23 | 58 / 35 / 23 | 48 / 30 / 18 |

Native/WASM agreement is unchanged. The remaining structural divergence is the
`DistanceField` seeding order: canonical feeds a non-transitive pairwise
comparator to `std::stable_sort` (undefined behaviour, but deterministic for a
given libstdc++), while the port uses the total-order band repair documented in
`DistanceField::new`. That repair changes which overhang cell is seeded first and
therefore the whole tree multiset. Exact Gate B parity would require reproducing
the C++ unstable ordering, not a parameter change.

Emission moved partway toward canonical in the same pass. `Layer::convertToLines`
now receives the derived half-spacing overlap, the fill driver clips against the
`0.5 * spacing` inset expolygon with holes preserved, and the consumer rejoins
contiguous tree-edge segments into one extrusion path per branch. Still not
ported: `smooth_polylines_corners` (canonical's default smooth factor is 0, so
this is inert on the recorded profile), `multiline_fill` for `fill_multiline > 1`,
and canonical `connect_infill` anchor hooks/contour routing. The per-region
`lightning_*_angle` / `fill_multiline` config keys and the nozzle-diameter source
are also still fixed constants rather than a resolved config surface.

The clipped comparison is **inconclusive** for each case. The exact
`reference.final_fills` absence reason in
`crates/slicer-wasm-host/tests/fixtures/lightning_gate/manifest.json` is
`FinalFillInput.policy needs per-region resolved angles the capture does not record`.
The recorded fill counts are **13 / 2 / 2 / 4 / 6**, in the table's case order;
these are recorded populations, not successful canonical clip comparisons.
Constructed-fill clipping checks do not establish canonical final-fill parity.
Final-fill contributor attribution remains limited: grouped/unioned fills cannot
be assigned complete canonical per-contributor provenance from this capture;
`combine_infill`/grouped-union provenance repair is not established by Gate B.

The seven named non-comparable populations are `origin_region_index`,
`per_node_provenance`, `sampled_segments`, `grounding.kind`,
`reference.final_fills`, `reference.policies`, and
`final_fill_contributor_attribution`. They remain explicitly
non-comparable rather than silently defaulted or counted as passes.
The contributor evidence records unavailable contributor-dispatch counts of
**21 / 1 / 2 / 2 / 1**, in the table's case order, all with the recorded reason
`unresolved contributor: surface created after the pre-anchor snapshot`.

Implementation notes:

- Canonical fixture geometry uses 1 nm units and is converted to PnP 100 nm units
  using `round-half-away-from-zero(v/100)` before planning; the two coordinate
  scales are not interchangeable.
- The test guest at
  `crates/slicer-wasm-host/test-guests/lightning-portability-guest/` is a root
  workspace member, not a `[workspace]`-sentinel guest. Its vestigial lockfile is
  excluded from guest-lock divergence analysis. The feasibility kernel's exact
  `clipper2-rust = "=1.1.0"` pin matches the root lock, so it cannot conflict with
  the 30 other guest lockfiles through that excluded vestigial lockfile.

The four integration acceptance filters in
`crates/slicer-wasm-host/tests/integration/lightning_portability_tdd.rs` are:

- `lightning_portability_tdd::planned_graph_native_and_wasm`
- `lightning_portability_tdd::gate_b_decision_is_truthful`
- `lightning_portability_tdd::rejects_canned_echo_and_fallback`
- `lightning_portability_tdd::outcome_records_gate_b`

AC-4's negative controls are validated against a known-good synthetic baseline,
and each corruption is rejected with its own named failure, including a well-formed
canned payload for a different case, an echoed input, and a region-isolated payload.

The outcome also records the observed child execution of
`planner::tests::clip_lightning_semantics_tdd`
(`modules/core-modules/lightning-infill/feasibility-kernel/src/planner.rs`).
Child commands have observed exit 0; the outcome writer cannot observe its own
still-running invocation's exit and records `null` with that explicit reason.
The enclosing test harness supplies the completion result.

`migration_eligible` is **false**: eligibility requires the conjunction of Gate A
pass, Gate B pass, independently recorded framework acceptance, and executed
artifacts. The named
blockers are `MIGRATION_BLOCKED_GATE_A` (A recorded **fail**),
`MIGRATION_BLOCKED_GATE_B` (B measured **fail**), and
`MIGRATION_BLOCKED_FRAMEWORK` (framework acceptance **not independently verified**
by this packet). The preceding A record is preserved as historical evidence;
this B record supersedes its statement that B had not executed, without changing
the A verdict or asserting canonical-parity migration acceptance.
The `(Gate A, Gate B, framework acceptance, executed)` conjunction computing
`migration_eligible` is exercised as a full truth table, with framework acceptance
recorded `Unverified` and named `MIGRATION_BLOCKED_FRAMEWORK`; an inconclusive
gate blocks eligibility just as a failed gate does, and unexecuted artifacts add
`MIGRATION_BLOCKED_UNEXECUTED`.
