# 125 — Rule on the port's per-tool (filament / extruder) config model

Type: grilling
Status: resolved
Assignee: wayfinder session (7bc04b51-67c6-43ed-b86d-a5941afc63b5) — claimed & resolved 2026-11-27
Blocked by: 154 (re-ground against `config-scope-resolution` ADRs 0067–0070; `resolve_per_tool_configs` and master's `overlay_resolved` were retired — formerly blocked on 126, resolved 2026-09-06)
Map: ../map.md

## Question

**Does this port adopt `tool_config:<idx>:<key>` as its per-tool config model,
model OrcaSlicer's `coFloats` lists directly, or take a hybrid — and does an
*extruder* axis exist separately from the *tool* axis?**

Graduated from the map's *"Whether the per-tool config model generalises — and
the ruling that follows"* fog patch, which ticket 118 made answerable.

**Read [118's asset](./118-asset-per-tool-config-inventory.md) first.** It holds
the per-stage inventory — ingest, resolution, module surface, composition — and
none of it is restated here. Re-deriving it wastes the session. The deferred Tier
D key count and ticket 119's key list are ledger facts: take them from
[04's tier table](./04-asset-tier-assignment.md) and ticket 119 at the moment of
the ruling, not from any earlier ticket's prose.

### The decision

Ticket 118 found the mechanism already exists and is general: a
`tool_config:<idx>:<key>` override namespace yielding a whole `ResolvedConfig`
per tool. What does *not* exist is anything that populates it from a real
OrcaSlicer project, because Orca spells per-filament config as a `coFloats` list
on one key. So the ruling is about which shape becomes canonical here:

1. **`tool_config:` is the model.** Add an ingest layer that explodes an Orca
   `coFloats` vector into per-tool overrides. Reuses everything already built;
   the Tier D keys stay scalars in `ResolvedConfig` and become per-tool by
   override. Cost: the ingest layer needs a per-key list of which keys are
   per-filament in canonical.
2. **Model `coFloats` directly.** Widen the deferred fields to `Vec` with
   `_for(tool)` accessors, following `filament_density` / `filament_density_for`.
   Ingest stays trivial; every read site changes, and the module boundary needs a
   list accessor it does not have.
3. **Hybrid** — ingest explodes vectors onto the existing axis, and only the keys
   canonical genuinely reads *as a whole vector* (e.g. `filament_density` for the
   tool count, flush matrices) stay lists.

### Sub-questions the ruling must settle

- **Does the tool axis need to reach unpainted regions?** Today a region's tool
  is known only from a `("material", ToolIndex(n))` paint variant chain, so an
  unpainted object has no tool identity before perimeter generation.
- **Does the module boundary get a per-tool surface** — a `get_float_list`
  accessor on `ConfigView` (host and WIT both lack one), a per-tool `ConfigView`,
  or a `resolve_for_tool(key, tool)` host function — or do modules keep indexing
  raw lists themselves?
- **Is an extruder axis separate from the tool axis in scope?** Canonical
  distinguishes per-filament from per-extruder vectors; this port has neither
  `extruder_printable_area` / `extruder_printable_height` nor a per-extruder
  `nozzle_diameter`, and `tool_config:<idx>:` indexes tools with no notion of the
  extruder carrying them.
- **Does `nozzle_diameter` move out of `extensions` into `ResolvedConfig`?** It
  must before it can be widened, whichever model wins.

### Why it is blocked on 126

`overlay_resolved` covers 29 of 83 declared fields, so a per-tool override on
most keys resolves and is then silently dropped. Any option above is unmeasurable
until that is closed — option 1 in particular would look broken for reasons that
have nothing to do with option 1.

### Obligations

- `/grilling` and `/domain-modeling`; this is a **HITL** ticket and the ruling is
  the human's.
- **Authoring rules 1–6 bind whatever follows**, rule 4 hardest: the answer must
  be the PnP way (modular pipeline, community extensibility), not a
  reproduction of canonical's coupling. Where this port's architecture affords a
  better answer, take it and record a divergence with rationale.
- Resolved when the model is chosen and written down precisely enough that the
  deferred keys can be sized against it — not when they are implemented. Declare
  no key as part of this ticket.

### Premise update (applied by ticket 156, 2026-11-26; source: [154 asset § 3](./154-asset-config-scope-regrounding.md))

The `overlay_resolved` 29-of-83 narrowing blocker is **retired** —
`resolve_per_tool_configs` and `overlay_resolved` are both deleted (ADR-0068 +
[ticket 162](./162-delete-production-dead-overlay-engine.md)); `ConfigScope::Tool(u32)`
sparse `ScopeDelta`s, `resolve_scope_stack` (precedence
`Global < Object < LayerRange < Modifier < PaintSemantic < Tool`) and two-pass
`ExpansionContext::tool_bases` already cover every non-denied key with exact
precedence. The five sub-questions re-grounded:

1. **Orca `coFloats`/`coInts`/`coBools` vector ingest — OPEN (HITL), sharper:**
   nothing explodes Orca arrays into `ConfigScope::Tool(i)`;
   `coerce_scalar_list` (`crates/slicer-config/src/ingestion.rs`) still collapses
   every scalar-declared list to element 0. `SCOPE_FILAMENT` / `SCOPE_PRINTER`
   remain GUI preset-routing labels only.
2. **Unpainted-region tool identity — OPEN (HITL), premise refined:**
   `extensions["extruder"]` is populated by `crates/slicer-model-io/src/loader.rs`
   and read by `LayerSelection` / `layer_executor` / `dispatch`; the gap is
   specifically `execute_region_mapping_inner`
   (`crates/slicer-core/src/algos/region_mapping.rs`) deriving tool identity from
   the material paint chain only.
3. **Module per-tool surface & `tool-count()` — OPEN (HITL):** no
   `get_float_list` / `require_float_list` or per-tool accessor on `ConfigView` /
   WIT `config-view`; `tool-count()` still returns 1 (zero core manifests declare
   `filament_density`).
4. **Separate extruder axis — OPEN (HITL).**
5. **`nozzle_diameter` home — OPEN (HITL), premise relaxed:** `ConfigScope::Tool`
   + `tool_bases` already carry per-tool `nozzle_diameter` from `extensions`, so a
   `ResolvedConfig` field is only required for direct `Vec` modelling or to stop
   relying on core manifests (one straggler: `run_slice_shared`,
   `crates/slicer-runtime/src/run.rs`, reads the raw source directly).

The `Blocked by:` header's `126` reference was already retired (resolved
2026-09-06); this ticket's only live gate is the HITL ruling itself.

## Answer

**Ruled 2026-11-27 (HITL grilling + domain modeling). Formalized in [ADR-0075](../../../adr/0075-two-tier-extruder-and-tool-config-model.md) and `GLOSSARY.md` (`Tool`, `Extruder`, `Filament map`).** No config keys were declared in this ticket.

### Summary of rulings

1. **Hybrid two-tier sparse-scope model (Q1, Q2):** Adopt a **two-tier** scope architecture — `ConfigScope::Extruder(u32)` (physical toolhead/nozzle) and `ConfigScope::Tool(u32)` (logical filament slot), connected by `filament_map` — with **registry-driven ingest explosion** of OrcaSlicer `coFloats`/`coInts`/`coBools`/`coStrings`/`coEnums` arrays. Per-extruder and per-tool keys stay **scalar-typed** in `ConfigSchemaRegistry` and `ResolvedConfig`; only genuinely whole-vector/relational keys (`flush_volumes_matrix`, `printable_area`, `filament_colour`, `extruder_colour`, `machine_max_*`, `filament_map`, `fill_authored_coloring`, `post_process`) remain lists.
2. **Scope precedence, wire encoding, and deny-list eligibility (Q6):**
   - Precedence: **`Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) < Tool(f)`**.
   - Wire prefix: `extruder_config:<u32>:<key>` joins `tool_config:<u32>:<key>` (decoded once at ingest; malformed syntax is fatal `ConfigIngestionError::MalformedScopeKey`, extending ADR-0068).
   - Eligibility: add `"extruder"` to `ALLOWED_DENIED_SCOPES` (extending ADR-0069).
3. **Explicit `vector_scope` schema attribute & array-explosion rules (Q7, Q11):**
   - Add a reconciled `vector_scope = "none" | "tool" | "extruder"` attribute on `RegistryEntry` (default `"none"`; disagreement across declarers is a fatal load error, matching `type`). `SCOPE_FILAMENT` / `SCOPE_PRINTER` stay GUI preset-routing labels only.
   - In `ConfigIngestor::tolerant`: an empty array `[]` on a `vector_scope` key is treated as unset with an `IngestionWarning`; a non-empty array `arr[0..N]` sets **`Global = arr[0]` only** (never `scope(0)`, so object/layer-range/modifier/paint overrides on regions using tool/extruder `0` are not clobbered by array element `0`) and populates `scope(i) = arr[i]` for `i >= 1`. Explicitly authored `tool_config:<idx>:<key>` / `extruder_config:<idx>:<key>` (including index `0`) always wins over array-exploded entries. `machine_max_*` stays `vector_scope = "none"`.
   - Strict `ConfigIngestor::new` (per-object and modifier deltas) continues rejecting arrays on scalar keys as fatal `TypeMismatch`.
4. **`filament_map` & canonical unauthored fallback (Q2, Q10, Q11):**
   - Orca's 1-based `filament_map` (`coInts`) converts at ingest to 0-based `Vec<u32>`, with a fatal bounds check against `extruder_count` (`0` or `> extruder_count` rejected).
   - Unauthored fallback matches canonical `Print::get_extruder_id`: when `extruder_count == 1`, every tool maps to `Extruder(0)`; when `extruder_count > 1`, tools map 1:1 to `Extruder(f)` (validated if `tool_count > extruder_count` without an authored `filament_map`).
5. **Unpainted-region tool identity (Q3):** Unify `execute_region_mapping_inner` (`crates/slicer-core/src/algos/region_mapping.rs`) with `LayerSelection` / `layer_executor` (`("material", PaintValue::ToolIndex(n))` paint chain → `extensions["extruder"]` → `0`) and precompute `target_configs` in `resolve_runtime_scopes` (`crates/slicer-runtime/src/run.rs`) for all object/modifier-referenced tools.
6. **Host-computed counts & immediate `filament_density` migration (Q4, Q8):**
   - Compute `tool_count` and `extruder_count` (each min `1`) once host-side during scope resolution from configured scopes, exploded array lengths, referenced tools, and `filament_map` — completely decoupled from `filament_density` and module declaration whitelists.
   - Migrate `filament_density` immediately from `Vec<f64>` on `ResolvedConfig` to scalar + `ConfigScope::Tool(u32)` (`vector_scope = "tool"`), bumping `RegionMapIR`'s wire version so zero one-off per-tool `Vec` exceptions remain.
7. **`nozzle_diameter` authoritative home (Q5):** Promote `nozzle_diameter` to `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`, `type = "float"`, default `0.4`, `vector_scope = "extruder"`, stored in `ResolvedConfig.extensions`), extend two-pass `ExpansionContext` with `extruder_bases` alongside `tool_bases`, and retire the raw `config_source` read straggler in `run_slice_shared`.
8. **Module-boundary WIT & SDK surface (Q4, Q9):**
   - `slicer:common/host-services`: keep truthful `tool-count() -> u32`; add `extruder-count() -> u32` and `extruder-for-tool(tool-index: u32) -> option<u32>`.
   - `slicer:config/config-types.config-view`: add `for-tool(tool-index: u32) -> option<config-view>` (resolving `Extruder(filament_map(t)) < Tool(t)`), `for-extruder(extruder-index: u32) -> option<config-view>` (both pre-filtered by the calling module's declared `[config.schema]` whitelist), plus typed `get-float-list` / `get-string-list` (and fail-closed Rust `require_float_list` / `require_string_list` on `ConfigView`) for whole-vector keys. No stage function signatures change.

### Graduated follow-on work (Q12)

- **[171 — Author packet — two-tier Extruder and Tool config model](./171-author-packet-two-tier-extruder-and-tool-config-model.md):** authors the two-file spec packet implementing ADR-0075 across `slicer-ir`, `slicer-config`, `slicer-core`, `slicer-schema` WIT, `slicer-wasm-host`, `slicer-sdk`, `slicer-runtime`, and `slicer-gcode`. The 11 open re-filed tickets previously blocked on 125 (`119`, `136`–`139`, `141`–`144`, `146`, `147`, plus `145` transitively via `141`/`144`) are re-gated on `171`.
- **[172 — Triage Tier D per-filament keys into packets](./172-triage-tier-d-per-filament-keys-into-packets.md)** (blocked on `171`): triages the deferred Tier D keys in [04-asset-tier-assignment.md](./04-asset-tier-assignment.md) into packets or direct-implementation tickets against ADR-0075.
