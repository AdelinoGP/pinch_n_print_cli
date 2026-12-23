---
packet: rust-audit-remediation_09_module-loading-and-error-boundaries
status: implemented
---

# Module-loading and error boundaries: ten findings that only fire on the bad path

## Goal

Ten findings stop being silent: a malformed external manifest is diagnosed and skipped
instead of aborting the whole module scan, a config-schema reconciliation disagreement
becomes `RegistryLoadError` instead of a panic, a duplicate `entity_id` and a malformed
`bed_shape` stop behaving like valid input, a builder default stops producing an
unloadable module, a malformed region id stops aliasing region 0 in guest glue,
`scheduled_layer_zs` stops being gated on one exact schema literal, `SliceRunError` and
`FinalizationOutputBuilder::apply_to` stop being stringly, `LoadedModuleBuilder::new` loses
its ignored argument, and `support-surface-ironing` stops discarding its push errors.

## Why

The census records ten `CONFIRMED` `FIX` rows, all `gcode_parity_risk: false`, all on the
same defect class: a boundary that cannot report what went wrong, so it either panics,
silently degrades, or discards the report. None of them changes a printed millimetre when
the input is well formed; every one of them changes what happens when it is not, which is
exactly the case a slicer cannot afford to get quietly wrong.

They are one packet because they are one seam: module ingestion, the config registry
assembled from module manifests, the guest↔host region-id contract, and the two
`Result`-shaped error types that carry those failures to the CLI. Fixing them together is
what makes the error path testable end to end — `BUG-11`'s skip has to be able to *report*
(`LoadDiagnostic`), `BUG-10`'s registry failure has to be able to *travel* — the
`RegistryLoadError` → `LiveModuleLoadError::Registry` seam already exists at the live
composite root, and the finding is that `ConfigBoundsIndex` panics instead of using it — and
`INC-08` is the type those reports land in at the `run_slice` boundary. Splitting them would leave three half-typed
seams and a fourth packet re-opening all three.

Each row was re-read against live source at authoring time, including `MX-012` (an `M1`
self-validated row) and the two rows whose census location names a production seam rather
than a library function. Two things the audit did not know, both confirmed here, change the
shape of the fix:

- **`BUG-11`'s "required by the pipeline" half does not exist yet.** `run_slice`'s startup
  DAG validation prints `SchedulerError::MissingDependency` as an *advisory* eprintln
  (`crates/slicer-runtime/src/run.rs`, the `startup DAG advisory` loop) and does not fail.
  So "diagnose and skip; fail only if a skipped module is required by the pipeline" needs
  the fail-closed half to be built, not merely preserved.
- **`MX-012`'s duplicate `begin_region` is behaviourally inert**, which decides how it can
  be pinned. `SupportOutputBuilder::begin_region` (`crates/slicer-sdk/src/builders.rs`) is
  a pure setter that writes `current_origin` from its arguments, so calling it twice with
  the same region overwrites the same value. The discard of `push_support_path`'s `Result`
  beside it is the observable half, and it is currently unobservable only because
  `push_support_path` has no capacity limit while its sibling `push_wall_loop` does.

## Scope

- In: `crates/slicer-scheduler/src/manifest.rs` ingestion — external failures diagnosed and
  skipped, integrated failures still fatal, the three `LoadErrorKind`s that ADR-0018 and
  ADR-0071 name as fatal still fatal on disk, the report carrying the skips.
- In: the fail-closed rule for a skipped module that a loaded module names in
  `compatibility.requires`, as a new typed `LiveModuleLoadError` variant raised by
  `crates/slicer-wasm-host/src/execution_plan_live.rs`.
- In: `crates/slicer-scheduler/src/config_resolution.rs::assemble_config_registry` losing its
  panic and `ConfigBoundsIndex` gaining a fallible module-schema constructor.
- In: `crates/slicer-gcode/src/error.rs::GCodeEmitError` gaining a duplicate-`entity_id`
  variant, and `crates/slicer-gcode/src/emit.rs`'s `emit_instance` raising it.
- In: `crates/slicer-model-io/src/loader.rs::bed_overflow_mm` distinguishing "fits" from
  "the plate polygon is malformed", and `crates/pnp-cli/src/main.rs::warn_if_off_bed`
  reporting the difference.
- In: `LoadedModule::max_ir_schema` becoming `Option<SemVer>` so a builder default means
  "no upper bound" instead of "reject every host".
- In: one canonical region-id parser owned by `slicer-ir`, the host delegating to it, and
  the `#[slicer_module]` glue propagating its failure at **all six** of its region-id parse
  sites instead of `unwrap_or(0)`: `__slicer_adapt_slice_regions`,
  `__slicer_support_plan_from_view`, `__slicer_adapt_perimeter_regions` (two sites),
  `layer_stage_helpers`' `WitOrderedEntityView` region-key drain, and
  `build_layer_infill_postprocess_glue`'s `sdk_prior_infill` conversion.
- In: `crates/pnp-cli/src/visual_debug.rs`'s schema-version gates becoming ordered
  comparisons, fixing `scheduled_layer_zs` at `1.4.0` and its four sibling chains with it
  (`strict_options`, `schema_supported`, `is_v1_2_plus`, `is_v1_4`).
- In: `SliceRunError` gaining a typed failure class and `FinalizationOutputBuilder::apply_to`
  returning a typed error.
- In: `LoadedModuleBuilder::new` losing its ignored fourth argument.
- In: `modules/core-modules/support-surface-ironing` losing its duplicate `begin_region` and
  propagating `push_support_path` failures, plus the capacity-constructor on
  `SupportOutputBuilder` that makes the propagation testable — enforced on every push that
  feeds the limited collection, `push_base_interface_path` included.
- Out: `BASE_SPEED` in `modules/core-modules/support-surface-ironing/src/lib.rs`. It is
  deferred to orca-gap issue 240 and must not be touched here, per the plan's per-packet
  note for #9.
- Out: the same discarded push-error pattern in `modules/core-modules/tree-support` and
  `modules/core-modules/traditional-support` (`let _ = output.push_support_path(path);` and
  the two `push_interface_path` calls each). Same class, no census row, and each would drag
  a third guest into this packet's rebuild. See Open questions.
- Out: `validate_support_family_pairing`'s discarded return value at
  `crates/slicer-wasm-host/src/execution_plan_live.rs` (the function returns `Ok(vec![error])`
  and the caller's `map_err` therefore never fires). Same "discarded diagnostic" class, no
  census row. See Open questions.
- Out: `MissingDependency`'s advisory status for modules that were *loaded* and then fail a
  different validation pass. This packet makes a *skipped* module fail closed; it does not
  reclassify the advisory loop.
- Out: `SchedulerError::IrVersionIncompatible`'s `required` field reporting `min_ir_schema`
  on a `max_ir_schema` violation. Pre-existing shape, no census row, and reclassifying the
  variant would churn `crates/slicer-runtime/tests/unit/dag_validation_tdd.rs`. See Open
  questions.
- Out: any WIT or IR schema bump. `record module-error { code, message, fatal }`
  (`crates/slicer-schema/wit/deps/common.wit`), `push-entity-to-layer`'s `result<_, string>`
  (`crates/slicer-schema/wit/deps/finalization-layer-finalization/finalization-layer-finalization.wit`)
  and `set-current-origin`
  (`crates/slicer-schema/wit/deps/ir-types.wit`) are untouched; the SDK-side types this
  packet types (`SliceRunError`, `FinalizationApplyError`, `SupportOutputBuilder::with_capacity`)
  are Rust-side only. Guests are still rebuilt, because `slicer-ir`, `slicer-sdk` and
  `slicer-macros` all change.
- Out: `docs/DEVIATION_LOG.md`. No row is filed: every finding here is a defect in this
  port, not a deliberate divergence from canonical, and all ten carry
  `gcode_parity_risk: false`.

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (`draft`): no Rust code symbol is
  consumed. Implementation must wait until that packet lands, so `build-guests --check`,
  `check-literals`, `check-test-quality`, `gen-config-docs --check` and `test --summary`
  fail closed. It matters more here than usual: three steps (`INC-01`, `INC-08`, `MX-012`)
  change crates every guest compiles (`slicer-ir`, `slicer-sdk`, `slicer-macros`), and one
  (`BUG-11`) changes what a *green* test means — a suite that cannot see a skipped module
  would report the same green for a scan that silently dropped it.

## Design notes

### `BUG-11` — diagnose and skip on disk, stay fatal for embedded manifests and ADR-mandated invariants

The settled decision is "diagnose and skip; fail only if a skipped module is required by the
pipeline". The two halves land in different crates because they need different information.

**Ingestion (`crates/slicer-scheduler/src/manifest.rs::load_modules_from_roots_with_integrated`).**
Today both loops end their per-manifest body in `?`:

```
let result = ingest_manifest(&manifest_path, &wasm_path)?;          // disk tiers
let result = ingest_manifest_text(registration.manifest_toml, …)?;  // tier 5
```

Split them, because they are not the same kind of input:

- **Disk tiers (external).** Except for the three kinds carved out in the next bullet, an
  `Err(LoadError)` becomes a `LoadDiagnostic { level: Error, path, field, message }` — the
  exact shape the already-skipped unreadable-root branch pushes via
  `discover_manifest_paths`' error arm — plus one `SkippedModule` record on
  `LoadModulesReport`. Scanning continues with the next manifest.
  [ADR-0056](../../adr/0056-integrated-modules-native-dispatch.md) §No-wasm builds is the
  **diagnostic-shape precedent** this mirrors — it says external modules found on the search
  path "are skipped with a loud per-module diagnostic naming the reason", for targets where
  the wasm host is compiled out. It is one sentence about a build-target shape, not authority
  for downgrading a fatal ingestion error: nothing in ADR-0056 relaxes a `LoadError` that an
  ADR declares fatal, and the carve-out below keeps those fatal.
- **Carve-out: the kinds an ADR calls fatal stay fatal on disk.** Three `LoadErrorKind`s are
  fatal by ADR, not by convention, so a disk manifest that raises one still aborts the scan
  with `Err(LoadError)` exactly as today:
  - `LoadErrorKind::CorePriorityMismatch { .. }` — ADR-0018 §Decision: "Core semantics MUST
    declare exactly the registered priority. Any other value is a fatal
    `LoadErrorKind::CoreSemanticPriorityMismatch`." The ADR's variant name is stale; the live
    enum spells it `CorePriorityMismatch` (`crates/slicer-scheduler/src/manifest.rs:643`,
    raised by `validate_region_splits`). The policy — core priorities are registry-exact and
    a mismatch is fatal — is what binds, and no ADR amendment is needed to honour it. (The
    similarly named `CorePriorityOutOfRange` is the unrelated `module.priority` range check
    and is *not* in this set.)
  - `LoadErrorKind::CommunityPriorityBelowFloor { .. }` — same ADR, next sentence: "Community
    semantics … MUST declare `priority >= 1000`. Lower priorities are a fatal
    `LoadErrorKind::CommunityPriorityBelowFloor`."
  - `LoadErrorKind::PaintOnlyWithoutRegionSplit` — ADR-0071 §Decision: "`paint_only = true`
    with no `[[region_split]]` entry is rejected at manifest load with
    `LoadErrorKind::PaintOnlyWithoutRegionSplit`", fail-closed because such a module "would
    be skipped on every layer".

  Implement the split as one predicate over the error kind — `fn
  is_adr_fatal_ingest_kind(kind: &LoadErrorKind) -> bool`, one documented arm per ADR clause
  — so the loop reads `if is_adr_fatal_ingest_kind(&error.kind) { return Err(error); }` and a
  later ADR that marks a fourth kind fatal is a one-arm edit rather than a second special
  case. Three consequences are worth stating because each reads like an inconsistency and is
  not:
  - **These three errors carry no module id.** `validate_region_splits` and
    `ingest_manifest_text`'s `paint_only` check set `field` (`"region_split"`,
    `"paint_only"`) and never a module id, so a skip would land `SkippedModule::module_id:
    None` and the fail-closed check in
    `crates/slicer-wasm-host/src/execution_plan_live.rs` could never see it. Propagating
    keeps the violation operator-visible as a hard failure instead of a diagnostic nothing
    correlates.
  - **Only three kinds are carved out, and "only" is deliberate.** ADR-0018's other
    per-manifest rejections (duplicate semantic, `value-type = "scalar"`) are stated as
    "rejects" with no "fatal", and the `module.priority` range pair
    (`CorePriorityOutOfRange`, `CommunityPriorityOutOfRange`) has no ADR clause at all — it
    encodes module execution order, not a region-split invariant — so both stay in the
    skippable set. The manifest is still rejected either way — it never becomes a loaded
    module and the reason is still reported — but the scan survives a bad copy, which is
    ADR-0056's first-root-wins premise.
  - **`report.skipped` therefore holds recoverable failures only.** The three fatal kinds
    return no report at all, so AC-N2's "report the skip, do not escalate" path and Step 3's
    `requires_modules` cross-check never contend with them.
- **Tier 5 (integrated, ADR-0056).** The manifest text comes from `include_str!` and is a
  build-time invariant, not user input; a failure means this repository is inconsistent
  with itself. It stays `Err(LoadError)`. ADR-0056 is explicit that integrated modules are
  "version-locked to the host by construction", which is a statement about
  `[compatibility]` values, not a licence to swallow a parse failure.

`SkippedModule` carries the id when the manifest parsed far enough to name itself, so the
pipeline can answer "was this the module something needs?" without re-parsing:

```
pub struct SkippedModule {
    pub path: PathBuf,
    pub module_id: Option<ModuleId>,
    pub reason: LoadError,
}
```

`LoadModulesReport` is `pub` and derives `Default`, so the new field needs
`pub skipped: Vec<SkippedModule>` with `#[derive(Default)]` still satisfied (`Vec::new()`).
`SkippedModule` needs `Debug + Clone + PartialEq` to keep the derive on the report.

**Fail-closed half (`crates/slicer-wasm-host/src/execution_plan_live.rs::load_live_modules_for_plan_manifest_first`).**
After the report returns and before the config registry is assembled, a skipped id that any
loaded module names in `requires_modules()` — or that a `[[region_split]]`-less
`requires_claims` holder expectation names, which the existing claim machinery covers — must
fail the load. Only the `requires_modules` half is new, because it is the one the advisory
loop currently lets through:

```
LiveModuleLoadError::SkippedRequiredModule {
    module_id: ModuleId,
    required_by: Vec<ModuleId>,
    reason: LoadError,
}
```

`required_by` is a sorted `Vec` (deterministic message text, `StageId`-style ordering by the
shipped `BTreeSet` habit) rather than a single id, because `com.core.wipe-tower` declares
three `compatibility.requires` entries and a second module may name the same skipped one.
Compare against `ModuleProvenance`: an integrated module is never in `skipped` (its failure
is fatal above), and neither is a disk manifest that raised one of the three ADR-mandated
fatal kinds, so the check is one pass over `report.skipped` × `report.modules`. A module
whose id could not be recovered (`module_id: None`) cannot be required by name, so it stays a
diagnostic only.

Do **not** widen this to "any skip fails the load". Search roots are user-writable and
ADR-0056's first-root-wins dedup across four disk tiers makes "a bad copy at a higher
tier" an ordinary mistake; a stray `.toml` that nothing requires must not break a slice
that would otherwise print. The AC pair for this rule is AC-2 (required → typed error)
and AC-N2 (unrequired → diagnostics only, load succeeds).

**Editions (ADR-0057) are unaffected.** `--no-integrated-modules` still means "pass an empty
tier-5 slice", not "treat integrated rows as skippable" — with no registrations the report
has no skip rows for them, and the skip-versus-fatal split above never sees one. ADR-0057's verbs
that list module provenance (`module diagnose`, `module config-schema`, `dag *`,
`support-preview`, `visual-debug`) simply gain the `Error` diagnostic and the `skipped`
row; none of them gains a new flag or a new failure mode.

**Consumers.** `crates/slicer-runtime/src/diagnose.rs::run_diagnose` already exits `1` on any
`Error`-level diagnostic and already returns `2` only when
`load_modules_from_roots_with_integrated` itself returns `Err`, so `pnp_cli module diagnose`
starts reporting skips with no code change — but `docs/17_agent_debugging.md`'s `2` bullet
lists "a malformed manifest **file** with bad TOML" as an example of that hard failure, and
once the disk tiers stop returning `Err` that example is false. `crates/pnp-cli/src/plugin_cmd.rs::run_plugin_page_data` looks a
module up by id and today would report `plugin module '<id>' not found in search paths` for a
skipped one; it must report the skip's own reason instead, which is the difference between an
operator finding the bad TOML in one step and in ten.

### `BUG-10` — one fallible registry constructor, no `expect` on module data

`crates/slicer-scheduler/src/config_resolution.rs::assemble_config_registry` is a
nine-line wrapper whose whole purpose is to convert `assemble_registry`'s `Result` into a
panic:

```
fn assemble_config_registry(declarations: &[ModuleDeclaration]) -> ConfigSchemaRegistry {
    assemble_registry(declarations, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("loaded module config schemas must reconcile: {error}"))
        .registry
}
```

ADR-0067 makes the disagreement a *load error* ("Type must agree across all declarers.
Disagreement is a load error."), so the panic is the wrong transport, not a design choice.
Note that the live composition root already does this correctly two files away:
`load_live_modules_for_plan_manifest_first` calls `assemble_registry(...).map_err(…Registry…)`.
Only `ConfigBoundsIndex` panics.

Shape:

```
fn assemble_config_registry(declarations: &[ModuleDeclaration])
    -> Result<ConfigSchemaRegistry, RegistryLoadError>;

// new, fallible, the only constructor that takes module schemas
ConfigBoundsIndex::try_from_modules<'a, I>(modules: I) -> Result<Self, RegistryLoadError>

// unchanged signatures
ConfigBoundsIndex::empty() -> Self           // host channels only, no declarations
ConfigBoundsIndex::from_declarations<I>(..)  // bounds declarations only, host registry
impl Default for ConfigBoundsIndex
```

`empty()` and `from_declarations` keep infallible signatures because **neither sees a module
declaration**: `empty()` assembles with an empty slice and `from_declarations` takes
`BoundsDeclaration` rows (key/min/max), not schemas. Both therefore reach
`assemble_registry` with only the static `HostChannels::from_live()` rows, where the only
`RegistryLoadError` arms (type/enum/vector-scope disagreement, selector/denied-scope
validation) need two declarations for one key. Implement them through one private
`fn host_only_registry() -> ConfigSchemaRegistry` carrying that argument in its doc comment,
and pin it with a scheduler test that `host_only_registry()` succeeds — so the remaining
`expect` is over compile-time data, not over a community module. Do not "fix" this by
deleting the `Default` impl or by falling back to `ConfigSchemaRegistry::default()` (which
drops the host keys that `resolve_scope_stack`'s `admission_set` needs).

`from_modules` is replaced, not kept: leaving a panicking constructor in a public API next
to its fallible twin invites the next caller to pick the short one. Fallout is two production
call sites (`crates/slicer-runtime/src/run.rs`, both
`ConfigBoundsIndex::from_modules(loaded.bindings.iter().map(|b| &b.module))`) and the test
call sites enumerated in `implementation-plan.md` Step 5.

**Reachability, stated plainly, because it decides what can be asserted.** In the shipped
`pnp_cli slice` path the panic is not reachable: `load_live_modules_for_plan_manifest_first`
reconciles the same module declarations through `assemble_registry` *before*
`crates/slicer-runtime/src/run.rs` builds
the bounds index, so the second assembly agrees and a conflict has already failed the load as
`LiveModuleLoadError::Registry`. The panic is reachable at the library boundary — any caller
that assembles `ConfigBoundsIndex` from a module set it did not pre-reconcile (SDK embedders,
community tooling, and the two `crates/slicer-runtime/src/run.rs` sites if they are ever
given a module list the live
loader did not produce). That is the plan's §1 "unreachable triggers are still fixed" case,
and it is why AC-4 drives the constructor directly and AC-5 asserts the wiring rather than
pretending a production slice can reach it.

### `INV-05` — a duplicate `entity_id` is a G-code defect, not a debug invariant

`crates/slicer-gcode/src/emit.rs`'s per-layer entity loop asserts
`debug_assert!(seen_entity_ids.insert(entity.entity_id), …)`. In a release build the insert
still happens and the violation is discarded, and the comment above it states the
consequence exactly: `speed_profiles_by_entity` and the travel-move lookups key on
`entity_id`, so a duplicate silently aliases one entity's profile onto another.

The loop already lives in `DefaultGCodeEmitter::emit_instance`, which returns
`Result<InstanceSummary, GCodeEmitError>` and is the single shared path for both the
by-layer and by-object drivers (`emit_from_reconciled_layers` calls it once per instance,
and the borrowed/owning entry points funnel into the same driver). So the fix is a variant
plus a `return Err`:

```
GCodeEmitError::DuplicateEntityId { layer_index: u32, entity_id: u64 }
```

`layer_index` is `layer.global_layer_index`, not the positional index. Adding the variant
makes `crates/slicer-runtime/src/postpass.rs`'s exhaustive `GCodeEmitError` → `PostpassError`
map non-exhaustive; the new arm maps to `PostpassError::GCodeEmit { message }` like its
neighbours, naming both the layer and the id.

Under `--features property_testing`, `crates/slicer-gcode/tests/property_gcode.rs` generates
entities; check its generator sets distinct `entity_id`s per layer before running it, or the
new hard error will surface as a property failure that looks like a regression.

### `INV-06` — "fits" and "cannot tell" are different answers

`crates/slicer-model-io/src/loader.rs::bed_overflow_mm` returns
`Option<(f32, f32)>` built on `bed_extent_mm`'s `Option`, so a `bed_shape` that is not a
plate — odd length, fewer than three points, non-finite coordinate, zero-area — collapses
into the same `None` as "the model fits", and
`crates/pnp-cli/src/main.rs::warn_if_off_bed` prints nothing. Canonical has no equivalent
warning at all (this is a port-invented safety net, `gcode_parity_risk: false`), so the right
fix is the one the audit names: say which answer it is.

```
pub enum BedOverflow {
    Fits,
    Exceeds { x_mm: f32, y_mm: f32 },
    Undetermined { reason: BedShapeDefect },
}
pub enum BedShapeDefect { TooFewPoints, OddCoordinateCount, NonFinite, Degenerate }
pub fn bed_overflow_mm(mesh: &MeshIR, bed_shape: &[f64]) -> BedOverflow
```

`bed_extent_mm` keeps its public `Option` signature (re-exported from `crates/slicer-model-io/src/lib.rs`, alongside the placement reader `bed_center_mm` used by `place_bare_mesh_on_bed`), so classify inside
`bed_overflow_mm` by re-deriving the defect from the same slice rather than changing the
shared helper's contract. `warn_if_off_bed` then emits a distinct message for
`Undetermined` — the model's fit is unknown, not confirmed.

The same silent fallback sits one layer up in `crates/pnp-cli/src/main.rs::read_bed_shape`:
a malformed `printable_area` in `--config` returns `None` from `parse_printable_area`,
which becomes `ResolvedConfig::default().printable_area` (250×250) with no word to the user.
Report it too — `warn_if_off_bed` cannot, because by then the plate looks well formed. Same
finding ("malformed bed_shape reads as 'fits'"), same commit.

### `INV-07` — a default must not describe an unloadable module

`LoadedModuleBuilder::new` defaults `max_ir_schema` to `SemVer::default()` — `0.0.0`.
`crates/slicer-scheduler/src/validation.rs::validate_ir_versions` rejects a module when
`!semver_lt(host, max_ir_schema)`, and no host is below `0.0.0`, so **every** module built
without an explicit `.max_ir_schema(...)` fails the gate. Twelve in-tree builder call sites
are in that state today (`crates/slicer-wasm-host/src/preparation_host.rs`'s
`#[cfg(test)]` fixtures and nine scheduler test helpers among them); production is safe only
because every shipped manifest declares the key through `required_semver`.

The honest type for "no upper bound" is `None`:

```
pub(crate) max_ir_schema: Option<SemVer>
pub fn max_ir_schema(&self) -> Option<SemVer>
```

- The builder setter keeps its `SemVer` parameter (`max_ir_schema(v: SemVer)`) and stores
  `Some(v)`, so all ~60 existing chained call sites keep compiling unchanged.
- `validate_ir_versions` becomes
  `semver_lt(host, min) || max.is_some_and(|max| !semver_lt(host, max))`.
- A manifest still **requires** the key (`required_semver(&root, …,
  "compatibility.max-ir-schema")?` → `Some`), so no wire contract moves and
  `docs/11_operational_governance_and_acceptance_gate.md`'s range rule is unchanged.

Reader fallout is one assertion: `crates/slicer-scheduler/tests/integration/manifest_ingestion_tdd.rs`
asserts `module.max_ir_schema() == semver(2, 0, 0)` and becomes `Some(semver(2, 0, 0))`.

### `INC-01` — one region-id rule, fatal on both sides of the WIT boundary

The host owns a strict rule (`crates/slicer-wasm-host/src/host.rs::parse_canonical_region_id`:
canonical decimal `u64`, no leading zeros, anything else a fatal contract error) with
**eleven** call sites in `crates/slicer-wasm-host/src` — seven in `host.rs`, three in
`marshal/in_.rs`, one in `marshal/out.rs` — beside the definition in `host.rs`.
The guest glue in `crates/slicer-macros/src/lib.rs` owns a laxer one and applies it at **six**
sites, spread over the three helper token streams it emits (`layer_light_helpers` for five
layer worlds, `layer_glue_helpers` for the other three, and `layer_stage_helpers` for all
eight) plus the one arm body that converts `prior_infill` before calling a helper:

- `layer_light_helpers` → `__slicer_adapt_slice_regions` — `r.region_id().parse().unwrap_or(0)`
- `layer_light_helpers` → `__slicer_support_plan_from_view` —
  `entry.region_id.parse().unwrap_or(*region_id)`
- `layer_glue_helpers` → `__slicer_adapt_perimeter_regions` — `r.region_id().parse().unwrap_or(0)`
- `layer_glue_helpers` → `__slicer_adapt_perimeter_regions` —
  `r.wall_source_region_id().map(|s| s.parse().unwrap_or(0))`
- `layer_stage_helpers` → the `WitOrderedEntityView` → `OrderedEntityView` drain —
  `e.region_key.region_id.parse().unwrap_or(0)`
- `build_layer_infill_postprocess_glue`'s arm body → the `sdk_prior_infill` conversion —
  `r.region_id.parse().unwrap_or(0)`

Those six are every `.parse()` in the file, so after the fix
`rg -n '\.parse\(\)' crates/slicer-macros/src/lib.rs` also reads as zero.

So the same malformed string is fatal host-side and becomes region `0` guest-side, where
region `0` is `DEFAULT_TOOL` (`crates/slicer-runtime/src/layer_executor.rs:41`) and the
unpainted region identity by host convention. What that costs is not a tool read but a
**region-identity collision**: `assemble_ordered_entities_with_support_identities` keys
`variant_tool_by_region` on the full `RegionKey { global_layer_index, object_id, region_id,
variant_chain }` (`crates/slicer-runtime/src/layer_executor.rs`), so an entity whose
`region_id` collapsed to `0` no longer matches the painted variant's key: `variant_tool` is
`None`, and the wall resolves further down the same chain —
`paint_tool.or(variant_tool).or(spatial_tool).or(modifier_tool).or(feature_tool_for_role(..)).unwrap_or(DEFAULT_TOOL)`
— to a different tool, or to `DEFAULT_TOOL`. The same collision reaches `region_map`'s
`base_key` lookup, which reads `config.extensions["extruder"]` per `RegionKey`, so a collapsed
id can also pick up a sibling region's modifier-volume tool. `path-optimization-default`'s
`tool_index_of` is *not* a witness here: it reads `entity.tool_index` directly, and its doc
comment states that `region_key.region_id` is a pure region identity that must not be read
for the tool.

The fix puts the rule in `slicer-ir`, the only crate both sides already depend on:

```
pub struct RegionIdParseError { /* carries the offending input */ }
pub fn parse_canonical_region_id(raw: &str) -> Result<RegionId, RegionIdParseError>
```

- `crates/slicer-wasm-host/src/host.rs::parse_canonical_region_id` becomes a one-line
  delegate (`slicer_ir::parse_canonical_region_id(raw).map_err(|error| error.to_string())`),
  so its eleven call sites and their `String` mapping are untouched. Keep the
  `pub(crate)` wrapper rather than rewriting eleven call sites.
- The macro crate already contains a correct helper, `__slicer_parse_region_id(raw) ->
  Result<u64, String>`, emitted inside the **finalization** world's glue and used once (the
  `entity.region_key.region_id` conversion). No layer world can see it, which is why those
  six sites carry `unwrap_or(0)` instead. Emit the same definition again from
  `layer_stage_helpers(stage)` in
  `crates/slicer-macros/src/lib.rs` — the one helper stream every `build_layer_*_glue`
  function splices (`#preamble #aliases #helpers #stage_helpers`), so the emitted `fn` is in
  the same `mod __slicer_<stage>_world_export` scope as both `layer_light_helpers` and
  `layer_glue_helpers` bodies and as the arm bodies themselves — and have its body delegate
  to `slicer_ir::parse_canonical_region_id`. One rule, one emitted definition per world (the
  eight layer worlds share `layer_stage_helpers`'s copy; the finalization world keeps its
  own), no third spelling.
- All six sites use that helper. `__slicer_support_plan_from_view` already returns
  `Result<_, ModuleError>`, so it takes `map_err(...)?` directly; the arm-body and
  `layer_stage_helpers` sites take the same `match … { Ok(v) => v, Err(e) => return
  Err(__slicer_error_out(e)) }` shape their neighbours already use for `from_config`. The
  two `__slicer_adapt_*_regions` helpers currently return a plain `Vec`, so they become
  `Result<Vec<_>, ModuleError>` and their eight call sites (the `build_layer_*_glue` arms)
  take that `match`.
- The failure is fatal (`ModuleError::fatal`), matching the host: a guest that cannot name
  the region it was handed cannot correctly attribute output, and degrading to region 0 is
  the defect being fixed.

**ADR conformity ([ADR-0003](../../adr/0003-macro-per-world-wit-conversions.md)), recorded
because this packet moves logic out of the per-world glue.**
ADR-0003 keeps WIT↔IR/SDK conversions generated per world and forbids hoisting them into a
shared crate, on one stated ground: every such conversion bridges at least one per-world
`wit_bindgen` type, and a guest's generated WIT types exist only inside its private
`mod __slicer_<world>_world_export`, so — in the ADR's words — "A plain shared function
cannot name them in its signature." `parse_canonical_region_id` names no bindgen type on
either side: its input is `&str`, its output is `slicer_ir::RegionId` (the IR crate's own
`u64`) and `slicer_ir::RegionIdParseError` is a plain struct there. It is a pure
`&str -> Result<u64, _>` decode of a wire string, not a conversion of a WIT *record*, so
ADR-0003's reasoning — which is about `wit_bindgen`-generated types existing only inside each
guest's private module — does not reach it; what the ADR freezes is the conversions that must
name those types, not a `&str`-to-`u64` decode whose only types live in `slicer-ir`. The
`__slicer_parse_region_id` wrapper that remains in the macro glue is still emitted per world
(inside `layer_stage_helpers` and, unchanged, inside the finalization glue), which is
ADR-0003's decision applied literally; only its body's rule moves. Record that reading in
Step 13 so a later review does not re-file this as an ADR-0003 violation.

**Rejected alternative, and why the "kept host-side" comment is now stale.**
`crates/slicer-wasm-host/src/host.rs`'s doc comment on `parse_canonical_region_id` says the
rule is kept out of `slicer-ir` "so a host-only boundary validator does not force a guest
rebuild". That rationale held while the validator *was* host-only; `INC-01` is the census
row recording that it is not. Both halves need the same rule, every guest is being rebuilt
by this packet anyway (`INC-08` changes `slicer-sdk`, `MX-012` changes a module), and two
divergent parsers are what produced the finding. Update the comment to state the new
ownership rather than leaving a normative-sounding justification for the old shape. No ADR
records the old placement — ADR-0003 governs the per-world conversions, not this pure decode
(see above) — so no ADR amendment is required.

**Testing note.** The glue is `#[cfg(target_arch = "wasm32")]`, so it cannot be exercised
from a host test. `crates/slicer-macros/tests/all_worlds_glue_tdd.rs` exists precisely for
this: it reads `crates/slicer-macros/src/lib.rs` and asserts structural properties of the
emitted worlds. Pinning
the six sites there is the repository's established mechanism for wasm32-only glue. Be exact
about what that is under the house standard: `docs/22_test_quality.md` §2.5 names the
source-grep assertion as a false-green pattern and requires a waiver naming what the guard
protects, and §5 makes an unwaived finding a gate failure — so the new test carries the same
`// test-quality: source guard — the glue is wasm32-only; protects <what>` waiver comment as
the five source guards already in that file (`macro_config_adapter_is_shared_across_worlds`,
`macro_has_no_local_ir_paint_value_to_wit_mapping`,
`macro_propagates_every_paint_conversion_error`,
`macro_returns_every_layer_drain_error_to_the_host`,
`macro_native_adapters_check_every_paint_bearing_output`). The behaviour of the rule itself
is a plain `slicer-ir` unit test.

### `INC-07` — order versions, do not enumerate them

`crates/pnp-cli/src/visual_debug.rs::run_model_source` computes

```
let scheduled_layer_zs: Option<Vec<f64>> =
    (req.schema_version == VERSION_1_3).then(|| schedule.iter().filter_map(|s| s.z).collect());
```

so a `1.4.0` request — a strict superset that the same file's `schema_supported` accepts —
silently drops the field. That gate is one of **five** equality chains over the same
supported set in the same file: `strict_options` (`== VERSION_1_1 || == VERSION_1_2 ||
== VERSION_1_3 || == VERSION_1_4`, no `VERSION` arm), `schema_supported` (`v == VERSION ||`
the same four), `is_v1_2_plus` (`== VERSION_1_2 || == VERSION_1_3 || == VERSION_1_4`),
`is_v1_4`, and this gate. Only `scheduled_layer_zs` is observably wrong today; the other four
are the same defect waiting for a `1.5.0` that both `schema_supported` and `strict_options`
would also have to learn about by hand.

Replace all five with one ordered comparison:

```
fn schema_rank(version: &str) -> Option<u8>   // 1.0.0 → 1, 1.1.0 → 2, … 1.4.0 → 5, else None
fn schema_at_least(declared: &str, floor: &str) -> bool
```

`scheduled_layer_zs` gates on `schema_at_least(req.schema_version, VERSION_1_3)`;
`strict_options` gates on `schema_at_least(schema_version, VERSION_1_1)` — over the supported
set that is exactly today's four-way equality, and over an unsupported string `schema_rank` is
`None`, so it stays `false` just as today's chain does; `is_v1_2_plus` and `is_v1_4` become
the same call with their own floor; `schema_supported` becomes `schema_rank(v).is_some()`.
`legend_version_for`'s chain stays as it is — it is a distinct fact (which legend a version
records) and its equality chain is exhaustive by construction over the supported set. After
the step, `rg -n '== VERSION_1_' crates/pnp-cli/src/visual_debug.rs` matches only
`legend_version_for`, which is the criterion AC-12's step is judged by.

### `INC-08` — classify, do not re-type the world

Narrowed by the plan's §4 to two types. Both keep their message text; what they gain is a
machine-readable class. Do not attempt to convert the ~82 construction sites into one
variant per message — that is a rewrite of `crates/slicer-runtime/src/run.rs`, not a
boundary fix.

`SliceRunError` keeps its `Display`/`Error` behaviour and gains a class:

```
pub enum SliceRunErrorKind { ModelIngestion, ConfigIngestion, ConfigResolution,
                             ModuleLoading, PlanAssembly, Execution, VisualCapture, Internal }
pub struct SliceRunError { kind: SliceRunErrorKind, message: String }
impl SliceRunError {
    pub fn new(kind: SliceRunErrorKind, message: impl Into<String>) -> Self;
    pub fn kind(&self) -> SliceRunErrorKind;
    pub fn message(&self) -> &str;
}
```

- One constructor per class (`SliceRunError::config_resolution(error)`,
  `::module_loading(error)`, …) so each of the 72 sites in `crates/slicer-runtime/src/run.rs`
  stays a one-line change and the class is chosen at the site that knows it.
- `From<String>` and `From<&str>` stay (they map to `Internal`) because
  `crates/slicer-runtime/src/preparation_lifecycle.rs`, `crates/slicer-runtime/src/pipeline.rs`
  and
  `crates/pnp-cli/src/visual_debug.rs` construct from `to_string()` in error-collapse paths
  where the class is genuinely lost. `pub String`'s field access (`.0`) is replaced by
  `message()`; the ~8 test sites reading `.0` are enumerated in the plan.
- The struct's fields become private. `crates/pnp-cli/src/visual_debug.rs` has a comment
  asserting "`SliceRunError` stays an opaque `pub String`" beside a variant match; update it,
  since it now names a property that no longer holds.

`FinalizationOutputBuilder::apply_to` (`crates/slicer-sdk/src/traits.rs:1509-1998`) returns
`Result<(), String>` over **17 error paths**, not 16: 14 `Err(format!(...))` returns inside
`apply_to`, plus three paths that propagate an error it never formats —
`validate_locked_entity_order`'s `return Err(error)` in the `SortLayer` arm (the helper at line
1111 formats `"locked entity block {tag} was split or reordered"` at line 1138), the annotation
merge's `.ok_or_else(|| format!("annotation references unknown layer {layer_index}"))?`, and
`?` on `crate::order_lock::remap_order_locks_to_global` at the end. Those 17 paths sit over the
five `MergeOp` variants, the annotation merge and the order-lock remap, and need 14 variants:

```
pub enum FinalizationApplyError {
    EntityNotFound { layer: u32, entity_id: u64 },
    PointCountMismatch { layer: u32, entity_id: u64, expected: usize, actual: usize },
    EmptyPathPoints { layer: u32, entity_id: u64 },
    UnclosedLoop { layer: u32, entity_id: u64 },
    LockedEntityGeometry { entity_id: u64 },
    LockedEntityBlockViolation { tag: u64 },
    SyntheticLayerOutOfBounds { index: u32, layer_count: u32 },
    LayerNotFound { layer: u32, op: ApplyOp },
    PositionOutOfBounds { layer: u32, position: u32, entity_count: u32 },
    PermutationLengthMismatch { expected: usize, actual: usize },
    PermutationIndexOutOfRange { index: u32, entity_count: u32 },
    PermutationDuplicateIndex { index: u32 },
    AnnotationUnknownLayer { layer_index: u32 },
    OrderLockRemap(String),
}
pub enum ApplyOp { InsertEntityAt, SetEntityOrder }
pub fn apply_to(self, layers: &mut Vec<LayerCollectionIR>) -> Result<(), FinalizationApplyError>
```

Three of those variants exist precisely because their failure reaches the caller without an
`Err(format!(...))`. `LockedEntityBlockViolation` carries the `u64` tag (`ExtrusionPath3D`'s
`order_lock` is `Option<u64>`, `crates/slicer-ir/src/slice_ir.rs:3387`) and replaces the
helper's `String`.
`AnnotationUnknownLayer` carries the `u32` `layer_index` each recorded annotation is keyed by.
`OrderLockRemap(String)` wraps the message
`remap_order_locks_to_global` (`crates/slicer-sdk/src/order_lock.rs:42-62`) produces —
`"order-lock tag 0 is invalid"` or `"unknown global tag {tag}"` — because that helper owns
tag validity and this step does not retype it. Do not collapse `LayerNotFound`'s two
spellings: the `op` field carries the distinction the message already makes
(`insert_entity_at: layer N not found` vs `set_entity_order: layer N not found`), so
`ApplyOp` needs a spelling both `Display` arms can print. The earlier draft's
`WallLoopsNotClosed` is dropped rather than split: the only unclosed-loop site is
`SetPathPoints`' `"a wall mutator dropped the closing repeat"` (line 1714), so
`UnclosedLoop` covers it and a second variant would have no site. `set_entity_order`'s own
`Result<(), String>` — the record-time Packet-58 rejection — is outside these 17 paths and
stays as it is.

Count the sites before rewriting, because the file-wide count is not `apply_to`'s:
`rg -n 'Err\(format!' crates/slicer-sdk/src/traits.rs` reports 16 lines — 14 in `apply_to`,
plus `validate_locked_entity_order:1138` and `set_entity_order:1402`.

Every variant's `Display` reproduces the substring its message carries today, because four
test files assert those substrings:
`crates/slicer-sdk/tests/finalization_builder_tdd.rs` (`"locked"` + `"geometry"` at line 136,
`"locked entity block"` at 166, `"entity_id"` + `"99"` at 509/514, `"synthetic"` + `"99"` at
560/565), `crates/slicer-runtime/tests/executor/finalization_builder_insert.rs:187`
(`"position 99 out of bounds"`),
`crates/slicer-wasm-host/tests/contract/finalization_annotation_access_tdd.rs`
(`"annotation references unknown layer 99"` at 130, plus the `"finalization merge failed"`
dispatch prefix at 153), and
`crates/slicer-runtime/tests/executor/finalization_mutation_roundtrip_tdd.rs:290,294` (the
`FatalModule` message must still contain `"entity_id"` and `"99"`). Two further files consume
`apply_to` without asserting any message:
`crates/slicer-runtime/tests/executor/finalization_builder_permute.rs` (`result.is_err()` only,
at line 176 — its `"twice"`/`"layer 0"` assertion at 214 is on record-time `set_entity_order`,
not on `apply_to`) and `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs` (a
`.expect(..)` success path).

ADR-0052 makes the length check normative: "`EntitySpeedProfile.factors.len()` MUST equal the
target entity's `path.points.len()` … `apply_to` enforces it with an `Err` and nothing
downstream re-checks." `PointCountMismatch` is that `Err`, typed. The two host seams
(`crates/slicer-wasm-host/src/dispatch.rs`, `crates/slicer-wasm-host/src/marshal/native.rs`)
keep their `FinalizationError::FatalModule { message }` mapping via `Display`, so the
operator-visible text is unchanged.

### `LLM-06` — delete the ignored parameter

`LoadedModuleBuilder::new` takes five positional arguments, the fourth of which
(`_legacy_world: impl Into<String>`) is stored nowhere and read nowhere. Call sites pass
`slicer_schema::TIER_LAYER` (`"layer"`), `String::new()`, or `"perimeters-module"` — three
different meaningless values for one dead slot, which is the clearest evidence it is dead.

Remove the parameter and its doc sentence. 140 call sites across 101 files drop one
argument; `cargo check --workspace --all-targets` enumerates any missed one, and removing
`slicer_schema::TIER_LAYER` from those call sites makes `use slicer_schema::…` unused in a
few files — delete those imports rather than adding `#[allow(unused_imports)]`.
`slicer_schema::TIER_LAYER` itself stays: it is a real schema constant with live consumers
(tier descriptors in `crates/slicer-schema/src/lib.rs`).

### `MX-012` — the observable half, and the structural half

`modules/core-modules/support-surface-ironing/src/lib.rs::run_support_postprocess` calls
`output.begin_region(...)` twice per region — once before the `polygons.is_empty()` guard and
once after it — and discards `push_support_path`'s `Result` in the inner loop.

- The duplicate call goes. The convention is `SupportOutputBuilder::begin_region`'s own doc
  comment in `crates/slicer-sdk/src/builders.rs` — "Pure setter — does not return `Result`.
  Call once per region before pushing that region's support output." — and `begin_region` is
  a pure setter, so keeping the first call (which is the one that also covers an empty region)
  is the convention-conformant choice. Cite the doc comment, not ADR-0022:
  [ADR-0022](../../adr/0022-explicit-per-region-origin-for-perimeter-output-builders.md)'s
  original consequences explicitly put the support stage out of scope ("`SupportIR` is flat
  (no per-region tool semantics)"), its normative text governs the perimeter builder, and
  although its 2026-09-08 amendment supersedes that exclusion, the ADR still does not state a
  once-per-region rule for support. The SDK doc comment does.
- The discard goes: `output.push_support_path(path).map_err(|message| ModuleError::fatal(2, message))?`.
  Fatal, because a dropped support path is missing geometry, which is not a
  log-and-continue condition.
- To make that propagation *testable*, `SupportOutputBuilder` gains the capacity constructor
  its sibling already has:
  `pub fn with_capacity(max_support_paths: Option<usize>, max_interface_paths: Option<usize>, max_raft_paths: Option<usize>) -> Self`,
  and **all four** pushes honour it — `push_support_path`, `push_interface_path`,
  `push_base_interface_path` and `push_raft_path` — with the existing message shape
  `"builder at capacity: <collection> (limit=N)"`. `push_base_interface_path` must be included
  even though its name does not say "interface": it pushes into the same `interface_paths` and
  `interface_path_origins` vectors as `push_interface_path`, so a limit enforced on only
  `push_interface_path` is bypassable by the base-interface call. `new()` keeps all
  three at `None`, so production behaviour is unchanged. This mirrors
  `PerimeterOutputBuilder::with_capacity` and its
  `crates/slicer-runtime/tests/contract/perimeter_builder_capacity_error_tdd.rs` precedent —
  the alternative (a test-only hook, or no test at all) produces either dead test surface or
  a placeholder test.

`BASE_SPEED` stays exactly as it is (deferred to orca-gap issue 240).

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

  Applies to `INC-01` (`crates/slicer-macros/**`), `INC-08` (`crates/slicer-sdk/**`) and
  `MX-012` (`modules/core-modules/support-surface-ironing/**`). `INC-01` and `INC-08` also
  edit `crates/slicer-ir/**` and `crates/slicer-sdk/**`, which every guest compiles, so both
  steps require a full `cargo xtask build-guests` rather than one module's artifact.
  `INC-07`, `INV-05`, `INV-06`, `INV-07`, `BUG-10`, `BUG-11` and `LLM-06` are host-only and
  feed no guest.

### Untyped-boundary blast radius

Three of these findings change crate edges that every guest depends on (`slicer-ir`,
`slicer-sdk`, `slicer-macros`). None adds a dependency, and none moves code *into*
`slicer-core` (the preflight checklist's guest-blast-radius trap): `INC-01`'s parser lands in
`slicer-ir`, which is already the shared leaf for both sides of the WIT boundary, and
`MX-012`'s capacity field stays in `slicer-sdk`. Land the three steps in the order the plan
gives them and rebuild guests at each, so a stale artifact cannot mask the next step's
failure.

### ADR conformance

No ADR is amended and no number is allocated. Each governing ADR, and the clause this packet
reads:

- [ADR-0018](../../adr/0018-region-split-priority-registry-and-canonical-order.md) and
  [ADR-0071](../../adr/0071-region-split-declaration-is-not-dispatch-gating.md) — `BUG-11`.
  ADR-0018's §Decision names two `LoadErrorKind`s fatal and ADR-0071's names one, which is why
  the disk-tier skip carves out exactly those three kinds and keeps them `Err`; §`BUG-11`
  carries the carve-out, the stale `CoreSemanticPriorityMismatch` spelling in ADR-0018, and why
  "only three" is deliberate. Honouring them is an implementation change, not an amendment —
  the code comes to the ADR, not the reverse.
- [ADR-0056](../../adr/0056-integrated-modules-native-dispatch.md) — `BUG-11`, two clauses
  doing two different jobs. The tier-5 dispatch contract ("Integrated modules are
  version-locked to the host by construction") is why an embedded manifest's parse failure
  stays fatal; §No-wasm builds ("skipped with a loud per-module diagnostic naming the reason")
  is the diagnostic-**shape** precedent for a module that cannot run. Neither sentence
  authorizes downgrading a fatal ingestion error, so the skip rule is this packet's own.
- [ADR-0057](../../adr/0057-three-editions-and-integrated-tier.md) — editions unaffected:
  `--no-integrated-modules` still means "pass an empty tier-5 slice", so no `skipped` row for
  an integrated module can exist (§`BUG-11`).
- [ADR-0067](../../adr/0067-unified-config-schema-registry.md) — `BUG-10`: "**Type** must
  agree across all declarers. Disagreement is a load error", which is precisely the transport
  the panic is replaced by (`RegistryLoadError`).
- [ADR-0052](../../adr/0052-per-point-speed-factor-contract.md) and
  [ADR-0072](../../adr/0072-context-aware-feedrate-resolution-preserves-factor-contract.md) —
  `INC-08`. ADR-0052 §1's "`EntitySpeedProfile.factors.len()` MUST equal the target entity's
  `path.points.len()` … `apply_to` enforces it with an `Err`" is the normative basis for
  `FinalizationApplyError::PointCountMismatch`, and it sits inside the same numbered decision
  ADR-0072 amends. ADR-0072 narrows that amendment to the `resolve_feedrate` mechanism and
  says so — "the `entity_id`-keyed carrier, profile length check at mutation application, …
  are retained" — so the length clause binds as written, and this packet cites both ADRs
  rather than ADR-0052 alone.
- [ADR-0062](../../adr/0062-order-lock-for-print-order-sensitive-extrusion-sequences.md) —
  `INC-08`. The lock is enforced "at every mutation point — InfillPostProcess commit,
  path-optimization proposal application, finalization merge, and cross-layer tool-cluster
  rotation — rejecting violations with a fatal, atomic contract error". The
  `LockedEntityBlockViolation { tag }` variant and AC-N8's byte-identical rollback assertion
  are that clause's typed spelling, not a new rule.
- [ADR-0073](../../adr/0073-full-source-variant-chain-identity-and-versioned-specialist-queries.md)
  — `MX-012`. Support-origin identity is the full source origin `(object_id, region_id,
  variant_chain)` (`SupportSourceKey`), which is exactly what
  `SupportOutputBuilder::begin_region` stamps onto every pushed path — so "once per region"
  and AC-N9's per-region attribution are identity questions, not tidiness.
- [ADR-0003](../../adr/0003-macro-per-world-wit-conversions.md) — `INC-01`; the conformity
  reading is recorded in that section's ADR-conformity note, and it turns on the parser naming
  no `wit_bindgen` type — a `&str`-to-`u64` decode, not a WIT record conversion. No amendment.
- [ADR-0022](../../adr/0022-explicit-per-region-origin-for-perimeter-output-builders.md) —
  `MX-012`, read and deliberately **not** cited as authority for the once-per-region rule: its
  normative text governs the perimeter builder, and the SDK doc comment states the support
  rule (AC-N9).

## Acceptance criteria

- **AC-1** A malformed external manifest no longer aborts the scan. With a root holding one
  valid module and one `.toml` missing its `[stage]` section, `load_modules_from_roots_with_integrated`
  returns `Ok`, `report.modules` contains exactly the valid module id, `report.diagnostics`
  contains one `DiagnosticLevel::Error` whose `path` is the malformed manifest and whose
  `message` contains `[stage]`, and `report.skipped` contains one `SkippedModule` whose
  `path` is that manifest and whose `reason.kind` is `LoadErrorKind::Schema`. `Schema` is not
  one of the three ADR-mandated fatal kinds (§`BUG-11`'s carve-out), so this fixture lands in
  the skippable set by construction rather than by accident of where ingestion gave up.
  Both fixtures are written through the `write_module_in(root, stem, manifest, with_wasm)`
  helper with `with_wasm = true`, because `ingest_manifest` calls
  `ensure_same_stem_wasm_exists` **before** it parses anything
  (`crates/slicer-scheduler/src/manifest.rs`) — a malformed manifest with no companion
  `.wasm` reports `LoadErrorKind::MissingWasm` and would never reach the `Schema` verdict
  the criterion asserts. The valid module needs its `.wasm` for the same reason (otherwise
  it is skipped too, and `report.modules` is empty).
  `cargo test -p slicer-scheduler --test scheduler_integration -- malformed_external_manifest_is_skipped_with_error_diagnostic`
- **AC-N1** An integrated registration's malformed manifest stays fatal. With
  `IntegratedModuleRegistration { manifest_toml: <TOML missing `[stage]`>, origin_label:
  "test-integrated" }`, `load_modules_from_roots_with_integrated(&[], &[registration])`
  returns `Err(LoadError)` with `kind == LoadErrorKind::Schema`, `path ==
  PathBuf::from("test-integrated")` and `message` containing `[stage]` — not a diagnostic,
  not a `skipped` row. Same verdict AC-N10 asserts for the ADR-mandated kinds on disk; the
  difference is provenance, not severity.
  `cargo test -p slicer-scheduler --test scheduler_integration -- malformed_integrated_registration_stays_fatal`
- **AC-N10** The ADR-mandated fatal invariant kinds stay fatal on disk. Three separate
  one-manifest roots — one per shape, because a fatal error ends the scan and
  `discover_manifest_paths` sorts the paths it returns, so a second manifest would make which
  one fails a question of file naming — each make
  `load_modules_from_roots_with_integrated(&[root], &[])` return `Err(LoadError)` rather than
  `Ok` + an `Error` diagnostic + a `skipped` row:
  - `paint_only = true` with no `[[region_split]]` → `LoadErrorKind::PaintOnlyWithoutRegionSplit`
    with `field == Some("paint_only")` (ADR-0071).
  - `[[region_split]]` with `semantic = "material"`, `priority = 101`, `value_type =
    "tool_index"` → `LoadErrorKind::CorePriorityMismatch` whose `semantic == "material"`,
    `given_priority == 101` and `expected_priority == 100` (ADR-0018).
  - `[[region_split]]` with a community `semantic` (any name outside
    `CORE_REGION_SPLIT_PRIORITIES`) at `priority = 999` →
    `LoadErrorKind::CommunityPriorityBelowFloor` whose `given_priority == 999` and
    `floor == 1000` (ADR-0018).

  Each fixture carries a valid `[stage]` and a companion `.wasm` (`with_wasm = true`) so the
  failure is the invariant under test, not `MissingWasm`; the returned `err.path` must be the
  fixture's own manifest. `paint_only = true` is prepended to the manifest text — TOML binds a
  bare key to the last table header, so appending it after `[hints]` would make it
  `hints.paint_only` and the round would pass for the wrong reason.
  `cargo test -p slicer-scheduler --test scheduler_integration -- adr_mandated_fatal_ingest_kinds_stay_fatal`
- **AC-2** A skipped module another module requires fails the live load with a typed error
  naming both. Two external manifests under one root — a valid one declaring
  `compatibility.requires = ["com.broken.required"]` and one whose `[stage]` section is
  missing, named `com.broken.required` — make
  `load_live_modules_for_plan_manifest_first` return
  `Err(LiveModuleLoadError::SkippedRequiredModule { module_id, required_by, .. })` where
  `module_id == "com.broken.required"`, `required_by == ["com.test.requirer"]`, and
  `reason.kind == LoadErrorKind::Schema`.
  `cargo test -p slicer-runtime --test integration -- live_module_loading_tdd::skipped_module_required_by_a_loaded_module_fails_the_live_load`
- **AC-N2** A skip that nothing requires does not fail the load. The same broken manifest
  beside a valid module that declares `compatibility.requires = []` makes
  `load_live_modules_for_plan_manifest_first` return `Ok(out)`, and `out.live.diagnostics`
  (`LiveModuleLoadOutput::diagnostics` inside `ManifestFirstLiveLoadOutput`) carries the
  `Error`-level entry naming the broken manifest — the skip is reported, not swallowed, and
  not escalated.
  `cargo test -p slicer-runtime --test integration -- live_module_loading_tdd::unrequired_skipped_module_loads_and_is_reported`
- **AC-3** `pnp_cli plugin page-data` names the ingest reason, not "not found". Run against a
  directory holding a module whose id the command asks for and whose manifest is missing
  `[stage]`, the command exits `1` and stderr contains both the requested module id and the
  missing-section diagnostic, and does **not** contain `not found in search paths`.
  `cargo test -p slicer-runtime --test plugin_acceptance_tdd -- plugin_skipped_manifest_reports_ingest_reason`
- **AC-4** A module-schema disagreement is a typed error instead of a panic. Two modules
  declaring a non-host key `test_conflict_key` with different `field_type`s
  (`float` vs `int`), passed to `ConfigBoundsIndex::try_from_modules`, return
  `Err(RegistryLoadError::TypeDisagreement { key, declarers })` where `key == "test_conflict_key"`
  and `declarers` names exactly those two module ids in sorted order (`declarers.len() == 2`).
  The test must complete by asserting on the `Err` — no `#[should_panic]`, which is what makes
  it a panic-free proof.
  `cargo test -p slicer-scheduler --test scheduler_integration -- config_schema_type_disagreement_is_a_typed_error`
- **AC-5** No panicking module-schema constructor remains, and every in-tree caller goes
  through the fallible one. This is a structural wiring criterion, deliberately: the live
  loader reconciles the same declarations first, so no production slice can reach the old
  panic (see §Design notes). `rg -n 'from_modules' crates/ modules/ xtask/` matches only
  `try_from_modules` and prose, `rg -n 'panic!\("loaded module config schemas must reconcile' crates/`
  matches nothing, and `crates/slicer-runtime/src/run.rs`'s two bounds sites compile only
  against `ConfigBoundsIndex::try_from_modules(..)?`-style propagation — the workspace does
  not build otherwise.
  `cargo check --workspace --all-targets 2>&1 | tee target/test-output.log`
- **AC-6** A builder-defaulted module is loadable. `LoadedModuleBuilder::new(id, version,
  stage, wasm_path)` with no `.max_ir_schema(..)` yields `max_ir_schema() == None`, and
  `validate_startup_dag` over a request containing that module and
  `host_ir_schema_version == CURRENT_SLICE_IR_SCHEMA_VERSION` reports no
  `DagValidationPass::IrVersionCompatibility` error — where the same request with
  `.max_ir_schema(semver(0, 0, 0))` does.
  `cargo test -p slicer-scheduler --test scheduler_integration -- builder_default_max_ir_schema_is_unbounded`
- **AC-N3** An explicit upper bound is still enforced. The same module with
  `.max_ir_schema(semver(0, 0, 1))` reports one `SchedulerError::IrVersionIncompatible`
  under `DagValidationPass::IrVersionCompatibility`, and a manifest-declared
  `compatibility.max-ir-schema = "0.0.1"` round-trips through ingestion as
  `Some(SemVer { major: 0, minor: 0, patch: 1 })`.
  `cargo test -p slicer-scheduler --test scheduler_integration -- explicit_max_ir_schema_is_still_enforced`
- **AC-7** A duplicate `entity_id` inside one layer is a typed emit error. For a layer with
  `global_layer_index == 3` and two `PrintEntity`s both carrying `entity_id == 7`,
  `DefaultGCodeEmitter::emit_gcode` returns
  `Err(GCodeEmitError::DuplicateEntityId { layer_index: 3, entity_id: 7 })`. It fails today
  by panicking under `debug_assert`, so record the RED as the panic message naming the same
  layer and id.
  `cargo test -p slicer-gcode --test gcode_emit_tdd -- duplicate_entity_id_is_a_typed_emit_error`
- **AC-N4** Distinct IDs are unaffected. The same two-entity layer with `entity_id` `7` and
  `8` returns `Ok`, both entities contribute extrusion commands, and each one's feedrate
  matches its own `speed_profiles` row (`8`'s factor never reaches `7`'s `F` token), which is
  the aliasing the assertion above prevents.
  `cargo test -p slicer-gcode --test gcode_emit_tdd -- distinct_entity_ids_keep_their_own_speed_profiles`
- **AC-8** A plate polygon that is not a plate is `Undetermined`, not `Fits`. For a unit-cube
  `MeshIR` and `bed_shape` values `[0.0, 0.0, 10.0, 0.0]` (even length `< 6` → too few points),
  `[0.0, 0.0, 10.0, 0.0, 10.0, 10.0, 0.0]` (odd length `>= 6` → odd count),
  `[0.0, 0.0, f64::NAN, 0.0, 10.0, 10.0]` (non-finite), and `[5.0, 5.0, 5.0, 5.0, 5.0, 5.0]`
  (degenerate), `bed_overflow_mm` returns `BedOverflow::Undetermined` with the matching
  `BedShapeDefect` variant — never `BedOverflow::Fits`.
  `cargo test -p slicer-model-io --test bed_placement_tdd -- malformed_bed_shape_is_undetermined`
- **AC-N5** The two real answers are unchanged: a 20×20 footprint on a 250×250 plate returns
  `BedOverflow::Fits`, and the same footprint on a 10×10 plate returns
  `BedOverflow::Exceeds { x_mm, y_mm }` with the same numeric values the current
  `Option<(f32, f32)>` `Some` arm reports (the existing assertions in
  `crates/slicer-model-io/tests/bed_placement_tdd.rs` are rewritten, not deleted).
  `cargo test -p slicer-model-io --test bed_placement_tdd -- bed_overflow_classifies_fits_and_exceeds`
- **AC-9** The CLI warns when the plate is malformed instead of staying silent. With a
  modelled `MeshIR` and a `bed_shape` that is `[0.0, 0.0, 10.0, 0.0]`, the bed-warning helper
  `bed_warning` returns `Some(msg)` naming the defect and the number of coordinates supplied;
  with a model that fits a well-formed plate it returns `None`; and `read_bed_shape` returns
  `(Vec<f64>, Option<String>)` so a malformed authored `printable_area` yields `(default_250x250,
  Some(warning))` with `warning` naming `printable_area` and the fallback, while a valid
  `printable_area` yields `(coords, None)`.
  `cargo test -p pnp-cli --bin pnp_cli -- bed_warning_reports_a_malformed_plate`
- **AC-10** One region-id rule, with the canonical spelling as the only accepted form.
  `slicer_ir::parse_canonical_region_id` returns `Ok(0)` for `"0"`, `Ok(18446744073709551615)`
  for its decimal string, and `Err` for `""`, `"00"`, `"007"`, `"+7"`, `" 7"`, `"7 "`,
  `"-1"`, `"0x7"`, `"7.0"` and `"18446744073709551616"`, each error's `Display` quoting the
  rejected input.
  `cargo test -p slicer-ir --test ir_tests -- canonical_region_id_accepts_only_the_canonical_spelling`
- **AC-N6** The host keeps its existing verdict and its existing message.
  `crates/slicer-wasm-host/src/host.rs::parse_canonical_region_id` delegates to the shared
  parser and still yields `expected canonical decimal u64 string with no leading zeros, got
  '01'` for `"01"` through both region views — the assertion
  `crates/slicer-wasm-host/tests/contract/variant_identity_accessors_tdd.rs::declared_keys_and_canonical_ids_are_enforced`
  makes today, which must keep passing unedited.
  `cargo test -p slicer-wasm-host --test contract -- declared_keys_and_canonical_ids_are_enforced`
- **AC-11** The guest glue no longer aliases a malformed id to region 0, at **all six** of its
  region-id parse sites, not just the two adapter helpers.
  `crates/slicer-macros/tests/all_worlds_glue_tdd.rs` asserts, over
  `crates/slicer-macros/src/lib.rs`:
  (a) no region-id parse falls back — zero occurrences of `parse().unwrap_or(0)` and of
  `parse().unwrap_or(*region_id)` in the whole file, which after the fix also means zero
  `.parse()` (the six live sites were every `.parse()` there was);
  (b) `__slicer_parse_region_id` is emitted in the shared layer stage-helper stream
  (`fn layer_stage_helpers(`) as well as in `fn build_finalization_world_glue(`, and its body
  calls `slicer_ir::parse_canonical_region_id`;
  (c) each of the six containing items routes through it — `fn layer_light_helpers(` (two
  calls: `__slicer_adapt_slice_regions` and `__slicer_support_plan_from_view`),
  `fn layer_glue_helpers(` (two: `__slicer_adapt_perimeter_regions`' `region_id` and its
  `wall_source_region_id` mapping), `fn layer_stage_helpers(` (one: the
  `WitOrderedEntityView` region-key drain) and `fn build_layer_infill_postprocess_glue(` (one:
  the `sdk_prior_infill` conversion) — extracted with the file's existing `top_level_fn` and
  counted with its existing `calls` helper, so a seventh fallback re-added to any of them
  fails on (a) and a deleted one fails on (c).
  The two `__slicer_adapt_*_regions` helpers return
  `::std::result::Result<::std::vec::Vec<_>, ::slicer_sdk::error::ModuleError>`.
  The test carries the `// test-quality: source guard — the glue is wasm32-only; protects
  <surface>` waiver the file's five existing source guards carry, because §2.5 of
  `docs/22_test_quality.md` names the source-grep assertion as a false-green pattern that
  requires a waiver and §5 of the same doc makes an unwaived finding a gate failure
  (`cargo xtask check-test-quality`). The waiver names the wasm32-only glue — the use the five
  existing guards in this file established — and the guard is also §2.5's own legitimate form
  (a): it pins the absence of the retired `parse().unwrap_or(0)` spelling, like
  `closure_api_is_fully_removed` pins a removed API.
  `cargo test -p slicer-macros --test all_worlds_glue_tdd -- region_id_parse_has_no_zero_alias`
- **AC-12** `scheduled_layer_zs` is emitted for a `1.4.0` model bundle. A request with
  `schema_version: "1.4.0"`, a model source and at least one tap produces a manifest whose
  `scheduled_layer_zs` equals the resolved layer-top Z schedule (one entry per
  `LayerPlanIR.global_layers` element), matching what the same request produces at `1.3.0`.
  `cargo test -p pnp-cli --test layer_range_scope_visual_debug_tdd -- scheduled_layer_zs_is_emitted_for_schema_1_4`
- **AC-N7** The version boundary is unchanged at its edges: a `1.2.0` request's manifest has no
  `scheduled_layer_zs` key at all (not `null`), a `1.3.0` request's does, and
  `schema_supported` still rejects `"1.5.0"` with the same validation error it rejects
  `"0.9.0"` with.
  `cargo test -p pnp-cli --test layer_range_scope_visual_debug_tdd -- scheduled_layer_zs_is_absent_below_1_3`
- **AC-13** `SliceRunError` is classifiable. A slice whose config is rejected by the
  resolver returns `SliceRunError` with `kind() == SliceRunErrorKind::ConfigResolution`; a
  slice whose module root holds a malformed manifest (with the module unrequired, so AC-N2's
  load succeeds) whose *required* module is missing returns
  `SliceRunErrorKind::ModuleLoading`; and `message()` still contains the pre-fix text for
  each (`"config resolution failed:"` and `"failed to load modules from"` respectively), so
  no operator-facing message changed.
  `cargo test -p slicer-runtime --test integration -- slice_run_error_carries_a_class`
- **AC-N8** `apply_to` reports typed failures. A `SetPointSpeedFactors` whose payload length
  differs from the target entity's point count returns
  `Err(FinalizationApplyError::PointCountMismatch { layer, entity_id, expected, actual })`
  with all four fields carrying the fixture's values; an `InsertEntityAt` beyond the target
  layer's entity count returns `Err(FinalizationApplyError::PositionOutOfBounds { .. })`; and
  the batch is still atomic — the layer vector is byte-identical to its pre-call state after
  either error. `Display` of each keeps the substring the existing tests assert. The same test
  covers the three paths whose error is never formatted by `apply_to` itself: a `SortLayer`
  that reorders a two-entity block sharing `order_lock == Some(8)` returns
  `Err(FinalizationApplyError::LockedEntityBlockViolation { tag: 8 })`, an annotation recorded
  for an absent layer returns
  `Err(FinalizationApplyError::AnnotationUnknownLayer { layer_index })`, and an entity carrying
  `order_lock == Some(0)` returns `Err(FinalizationApplyError::OrderLockRemap(_))` whose
  `Display` still contains `order-lock tag 0 is invalid`.
  `cargo test -p slicer-sdk --test finalization_builder_tdd -- apply_to_reports_typed_failures_atomically`
- **AC-14** A rejected support-path push is fatal, not discarded, and no push bypasses the
  limit. Driving `SupportSurfaceIroning::run_support_postprocess` with a
  `SupportOutputBuilder` built by `with_capacity(Some(0), None, None)` over one region
  carrying one square polygon returns `Err(ModuleError { fatal: true, .. })` whose message
  contains `builder at capacity` and `support_paths`, where the live code returns `Ok(())`
  and drops every path. In the same file, a builder built by
  `with_capacity(None, Some(0), None)` rejects **both** `push_interface_path` and
  `push_base_interface_path` with `builder at capacity: interface_paths (limit=0)` — the two
  push into the same `interface_paths`/`interface_path_origins` vectors
  (`crates/slicer-sdk/src/builders.rs`), so a limit enforced on only one of them is
  bypassable.
  `cargo test -p slicer-runtime --test contract -- support_builder_capacity_error_tdd::capacity_zero_support_paths_is_fatal`
- **AC-N9** Region attribution survives the duplicate's removal. For two regions in one call —
  the first with polygons, the second with none — every pushed support path carries the first
  region's full `(object_id, region_id, variant_chain)`, and the empty region pushes no paths
  while leaving no path attributed to it. This pins the SDK contract the deleted second
  `begin_region` violated: `SupportOutputBuilder::begin_region`'s doc comment in
  `crates/slicer-sdk/src/builders.rs` — "Call once per region before pushing that region's
  support output". (ADR-0022 is not the authority for this: its original consequences put the
  support stage out of scope because `SupportIR` was flat, and while its 2026-09-08 amendment
  supersedes that exclusion, the ADR's normative text governs the perimeter builder. The
  once-per-region rule for support is the SDK doc comment above.)
  `cargo test -p slicer-runtime --test contract -- support_builder_capacity_error_tdd::each_region_tags_only_its_own_paths`
- **AC-15** `LoadedModuleBuilder::new` takes four positional arguments. Every in-tree call
  site compiles against the four-argument form,
  `rg -n '_legacy_world:' crates/ modules/ xtask/` returns nothing (scoped to the parameter
  binding so the unrelated `every_generated_manifest_omits_the_legacy_world_key` test in
  `crates/pnp-cli/src/module_new.rs` stays untouched), and the builder's doc comment no longer
  describes an ignored slot.
  `cargo check --workspace --all-targets 2>&1 | tee target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-scheduler --test scheduler_integration 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_unit 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_contract 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-gcode --test gcode_emit_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-model-io --test bed_placement_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-ir --test ir_tests 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-macros --test all_worlds_glue_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-sdk --test finalization_builder_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test plugin_acceptance_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e 2>&1 | tee target/test-output.log`
- `cargo xtask test --summary --properties --property H-CONFIG-BOUNDS --tier routine 2>&1 | tee target/test-output.log`
  (registry-backed runner for `property_config.rs`: `proptest_config_scalar_bounds` requires
  the registry property context and fails by design with `missing_property_context` under a
  plain `cargo test`)
- `cargo test -p slicer-scheduler --features property_testing --test property_config_contracts 2>&1 | tee target/test-output.log`
  (the contracts binary is registry-context-independent and runs under a plain `cargo test`)
- `cargo test -p pnp-cli --test layer_range_scope_visual_debug_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p pnp-cli --bin pnp_cli 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests` then `cargo xtask build-guests --check` (exit 0; exit 3 is an
  infrastructure error, not a pass)
- `cargo xtask check-literals`, `cargo xtask check-test-quality`,
  `cargo xtask check-deviations --check`
- `cargo xtask test --summary --workspace` (closure gate only, after every narrower command
  above is green, per AGENTS.md §Test Discipline)

## Docs impact

- `docs/04_host_scheduler.md` §"Manifest ingestion" — the sentence "TOML schema errors
  produce a structured `LoadError` with file path and field name. No module is silently
  skipped." now states the two-tier rule: an external manifest that fails ingestion is
  recorded as an `Error` diagnostic plus a `SkippedModule` and the scan continues; an
  integrated (embedded) manifest that fails is fatal; and a skipped module that a loaded
  module declares in `compatibility.requires` fails the live load with
  `LiveModuleLoadError::SkippedRequiredModule`. Locate the paragraph with
  `rg -n 'No module is silently skipped' docs/04_host_scheduler.md` rather than a line pin.
  `rg -q 'SkippedRequiredModule' docs/04_host_scheduler.md`
- `docs/04_host_scheduler.md` § the `LoadedModule` field listing — `max_ir_schema` becomes
  `Option<SemVer>` ("absent means no upper bound"). `rg -q 'Option<SemVer>' docs/04_host_scheduler.md`
- `docs/17_agent_debugging.md` § `module diagnose` exit codes — the `2` bullet currently
  names "a malformed manifest **file** with bad TOML or a missing companion `.wasm`" as a hard
  loader failure. Both are disk-tier ingest failures, so `BUG-11` turns them into `error`-level
  diagnostics (plus `skipped` rows) and exit `1`; the `2` bullet keeps the hard loader
  boundary, which after this packet has exactly two shapes: an integrated (tier-5)
  registration's own manifest failing ingestion — a build-time invariant, not user input
  (ADR-0056) — and a disk manifest that violates an invariant ADR-0018 or ADR-0071 calls fatal
  (`CorePriorityMismatch`, `CommunityPriorityBelowFloor`, `PaintOnlyWithoutRegionSplit`;
  §`BUG-11`'s carve-out), which stays a hard failure by design. Edit the two bullets
  in place: move the malformed-manifest case into the `1` bullet and state the narrowed `2`
  over those two shapes.
  Do **not** move the unreadable `--module-dir` root into `2`: the live `1` bullet already
  covers it ("that root is skipped and reported as an `error`-level diagnostic naming it, not
  a hard failure"), and that stays true. While editing that bullet, correct its parenthetical
  too: `run_diagnose` calls `load_modules_from_roots_with_integrated`, not
  `load_modules_from_roots` (`crates/slicer-runtime/src/diagnose.rs`), and after this packet
  the only `Err`s that survive are the tier-5 one and the three ADR-mandated kinds. Locate the
  `2` bullet with
  `rg -n 'the module loader itself failed' docs/17_agent_debugging.md`. Two checks, both absent
  from the live doc today, so each fails until the edit lands:
  `rg -q 'a malformed external manifest' docs/17_agent_debugging.md` (the `1` bullet now owns
  that case) and `rg -q 'an integrated tier-5 registration' docs/17_agent_debugging.md`
  (the `2` bullet no longer names a recoverable disk manifest).
- `docs/19_visual_debug.md` §"Layer Schedule Readout (schema 1.3.0)" — the field is present
  for `1.3.0` **and every later declared version** (`1.4.0` today), absent for `1.0.0`–`1.2.0`
  and for a standalone G-code source or a tap-less model request.
  `rg -q 'and every later declared version' docs/19_visual_debug.md`
- `docs/03_wit_and_manifest.md` §`[compatibility]` — no change: `max-ir-schema` remains a
  required manifest key with the same exclusive-upper-bound meaning. Confirm the statement
  survives: `rg -q 'exclusive upper bound' docs/03_wit_and_manifest.md`
- `docs/05_module_sdk.md` § builder capacity table — gains the `support-output-builder` row
  (`with_capacity(Some(n), …)` → `"builder at capacity: support_paths (limit=N)"`), matching
  the existing perimeter/infill rows. `rg -q 'support_paths' docs/05_module_sdk.md`
- `docs/05_module_sdk.md` § SDK error surfaces — an **addition**, not a rewrite. No sentence in
  that file describes either type today: `rg -n 'SliceRunError' docs/*.md` matches nothing. The
  `Result<(), String>` statements that do exist belong to other surfaces and stay as they are —
  the return bullet under `#### SupportGeometryOutput::push_diagnostic`, the sentence opening
  §"`PerimeterOutputBuilder` failure modes" ("Every write method returns `Result<(), String>`"),
  and the five record-time signatures in §"Finalization Mutation API
  (`PostPass::LayerFinalization`)" (`push_entity_with_priority`, `modify_entity`,
  `sort_layer_by`, `insert_synthetic_layer_after`, `push_entity_to_layer`, at lines
  2172/2191/2215/2229/2245). Those five keep `Result<(), String>` in this packet; `apply_to` —
  the one signature that changes — has no entry in that section at all, which is why this is an
  addition. Add a subsection after the existing `ModuleError` builder subsection that names
  `SliceRunError`'s `kind()`/`message()` accessors (and what `SliceRunErrorKind` classifies) as
  the type a module author meets when a stage failure reaches `run_slice`, and
  `FinalizationOutputBuilder::apply_to`'s `Result<(), FinalizationApplyError>` with its
  variants grouped by op. Two checks, both red against the live doc today because neither name
  appears in it: `rg -q 'FinalizationApplyError' docs/05_module_sdk.md` and
  `rg -q 'SliceRunError' docs/05_module_sdk.md`
- `docs/DEVIATION_LOG.md` — no row added or edited and no deviation id consumed
  (`rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1` should report the same
  highest id before and after): `cargo xtask check-deviations --check`

## Open questions

- `[FWD]` `validate_support_family_pairing` is a discarded diagnostic one function away from
  this packet's `BUG-11` fix: it returns `Ok(vec![error])` when a support planner has no
  renderer, and `crates/slicer-wasm-host/src/execution_plan_live.rs` drops the returned vec
  (`map_err` can never fire). It is not a census row in this program, and making it fatal
  would change behaviour for every community support module. Recommended: leave it in this
  packet, and file it as a new census row (or fold it into Packet 19) rather than silently
  widening scope. If the implementer finds a second census row already covering it, absorb it
  here and say so in `## Deviations`.
- `[FWD]` The same discarded push-error pattern exists in
  `modules/core-modules/tree-support/src/lib.rs` and
  `modules/core-modules/traditional-support/src/lib.rs` (`let _ = output.push_support_path(path);`
  plus two `push_interface_path` discards each). Not this packet's rows; fixing them here
  would add two guest rebuilds and two modules' fixture sweeps to a packet already touching
  three guest-input crates. Recommended: a follow-up row, with `MX-012`'s
  `SupportOutputBuilder::with_capacity` as the ready-made test lever.
- `[FWD]` `SchedulerError::IrVersionIncompatible` reports `required: module.min_ir_schema`
  even when the violation was `max_ir_schema` (the variant has one `required` slot for two
  bounds). `AC-N3` pins today's behaviour rather than changing it. Decide whether the variant
  grows a bound discriminator — recommended: no, leave it to the `dag_validation_tdd` owner,
  because the message is already advisory-shaped and the fix would churn a test file this
  packet does not otherwise touch.
- `[FWD]` `INV-06`'s `read_bed_shape` half widens the census row's literal location
  (`bed_overflow_mm`, `warn_if_off_bed`) to a third function in the same file. It is the same
  defect — a malformed authored `printable_area` silently becomes 250×250 — but it changes
  what the CLI prints for a config the user wrote badly. If the implementation review prefers
  the strictly-literal row, land `bed_overflow_mm` + `warn_if_off_bed` and file
  `read_bed_shape` as its own row.

## Deviations

Recorded at closure (step 17). No `docs/DEVIATION_LOG.md` row was added and no
DEV id was consumed (highest id re-derived at closure: DEV-211, unchanged).
The `[FWD]` open questions above remain open; none was absorbed into this
packet.

- **Step 15 / AC-13 — ModuleLoading fixture realization.** The criterion's
  prose reads "a slice whose module root holds a malformed manifest (with the
  module unrequired, so AC-N2's load succeeds) whose *required* module is
  missing". The implemented fixture (`slice_run_error_tdd.rs::
  slice_run_error_carries_a_class`, case 2) realizes "required module is
  missing" as *missing from the loaded set because its own manifest is
  malformed* — the root holds an unrequired malformed manifest (AC-N2's
  reported-not-escalated skip) beside a valid module whose
  `compatibility.requires` names a module that was skipped for a missing
  `[stage]`, so the live load fails closed with
  `LiveModuleLoadError::SkippedRequiredModule`. Every AC-13 assertion passes
  as written (`kind() == SliceRunErrorKind::ModuleLoading`, `message()`
  contains `"failed to load modules from"`); only the fixture realization of
  "missing" differs from the most literal reading (a required module absent
  from disk entirely). That literal reading cannot produce the asserted
  message: the DAG edge computation drops `requires` pointing at an unloaded
  id (`slicer-scheduler`'s `requires_pointing_at_missing_module_is_dropped`),
  and `run_slice` treats the startup DAG's `MissingDependencies` pass as an
  advisory `eprintln`, so only the skipped-required path reaches the
  `"failed to load modules from"` wrapper. The interpretation is documented in
  the test's doc comment.
- No other step diverged from its acceptance criteria: steps 1–14 and 16
  closed with every criterion passing as written (checkpoint commits
  `be59ae23` … `3528d185`), and step 15's remaining criteria (the
  `SliceRunError`/`SliceRunErrorKind` contract, the site conversions, the
  message-preservation proof) landed exactly as specified.

### Review iteration 1 addendum (recorded at the review-fix checkpoint)

- **Verification-command correction (review blocker 1).** The §Verification list and
  implementation-plan Steps 5/17 previously prescribed bare
  `cargo test -p slicer-scheduler --features property_testing --test property_config --test property_config_contracts`,
  which fails by design: `property_config.rs::proptest_config_scalar_bounds` enforces the
  registry property context and panics with `missing_property_context` under a plain
  `cargo test` (the intended plain-run result per `crates/slicer-sdk/src/test_support/property_testing/run.rs`).
  All four occurrences now prescribe the registry-backed runner
  (`cargo xtask test --summary --properties --property H-CONFIG-BOUNDS --tier routine`) for
  `property_config.rs` plus the plain run of the context-independent
  `property_config_contracts` binary. Re-run evidence at this checkpoint:
  registry run `VERDICT: PASS` / exit 0 (`target/review1-r1-propbounds.log`);
  contracts binary `test result: ok. 5 passed; 0 failed` (exit 0).
- **Closure-gate flake observed and disclosed (review blocker 2).** The closure gate
  `cargo xtask test --summary --workspace` was re-run twice at this checkpoint. Run A
  failed on `slicer-runtime --test executor`:
  `cube_4color_gcode_output_tdd::cube_fuzzy_painted_face_jitter_present_on_painted_face_only`
  panicked ("fuzzy face point count (12) is NOT > 2× clean face point count (12)"),
  `VERDICT: FAIL`, exit 101 (`target/review1-workspace-summary.log`). Run B passed:
  `VERDICT: PASS`, exit 0, 526 ok result lines, no `panicked at` and no `failures:` block
  (`target/review1-workspace-summary-run3.log`; sub-agent FACT: PASS). The failing test is
  outside this packet's diff — `git log 7260f65c..HEAD` lists no commits for
  `crates/slicer-runtime/tests/executor/cube_4color_gcode_output_tdd.rs`,
  `modules/core-modules/fuzzy-skin/`, `resources/`, or `crates/slicer-runtime/tests/fixtures/` —
  and it is non-reproducible outside the full-workspace load: 3/3 isolated runs and 7/7 full
  `slicer-runtime --test executor` bucket runs pass on this HEAD (with and without
  `--features slicer-core/host-algos`), while the identical workspace command passed on
  byte-identical code 45 minutes before run A (step-17 closure run, `VERDICT: PASS`). The
  intermittent failure is therefore recorded here as an observed pre-existing flake under
  full-workspace load, not as a packet regression; no test, tolerance, or gate was weakened
  or skipped to obtain the passing run, and both outcomes are preserved in `target/`.
