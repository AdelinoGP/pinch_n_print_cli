# Pinch 'n Print — Intermediate Representation (IR) Schemas

**What this covers:** every IR struct that crosses the host/module boundary —
its fields, its `schema_version`, and the normative contracts governing how it
is produced and consumed.

**Who it's for:** module authors reading or writing IR, and anyone changing an
IR type (the versioning contract at the end of this file binds you).

**Prerequisites:** `00_project_overview.md` for crate layout;
`01_system_architecture.md` for which stage produces which IR. The coordinate
rules in `08_coordinate_system.md` are assumed throughout — every integer
coordinate below obeys them.

All IRs are defined in `crates/slicer-ir/src/`. They are the shared contract between the host and all modules. IR types are re-exported by the SDK crate for module authors.

The Rust types under `crates/slicer-ir/src/` are the normative implementation of this contract. This document records the boundary semantics, invariants, and source references; if prose here disagrees with code, treat the discrepancy as a documentation bug to be filed against this document.

- `crates/slicer-ir/src/slice_ir.rs` — most IR structs (Slice/Perimeter/Infill/Support/LayerCollection/GCode and their nested types).
- `crates/slicer-ir/src/resolved_config.rs` — `ResolvedConfig` and config-merge helpers.
- `crates/slicer-ir/src/entity_id.rs` — `LayerEntityIdGen` and stable-id contract.
- `crates/slicer-ir/src/validation.rs` — `validate_travel_anchors`.

Every IR struct carries `schema_version: SemVer`. The host enforces compatibility at module load time. The IR numbers are not contiguous: this document defines no IR 1 or IR 5.

## ⚠️ **Coordinate System**

All `Point2` integer coordinates use **1 scaled integer unit = 100 nm (10⁻⁴ mm)**. The scaling factor is **10_000** (multiply mm by 10_000 to get units). `f32` fields are in millimeters unless annotated otherwise.
Never construct `Point2` with raw integer literals. Use `Point2::from_mm(x, y)` or `mm_to_units()`.
**This is NOT the same as OrcaSlicer**, which uses 1 unit = 1 nm (scaling factor 1_000_000). When porting any OrcaSlicer coordinate constant, divide it by 100. See `08_coordinate_system.md` for the full reference including a conversion table and porting checklist.

## Coordinate Precision & Determinism (Normative)

The canonical mm↔units conversion rules and determinism bounds are defined in
`docs/08_coordinate_system.md` § "Conversion & Determinism (Normative)", the
single source of truth for coordinate conventions. They are not restated here.

Invalid numeric values:

- `NaN` and `±Inf` in config numeric fields are rejected at config
  resolution: `check_scalar` in
  `crates/slicer-scheduler/src/config_resolution.rs` requires `is_finite()`
  and raises `ConfigResolutionError::OutOfRange` otherwise. No blanket
  validator covers every IR numeric field; IR-side enforcement is per-field.
- Denormal/subnormal values are normalized to zero at the parse and
  boundary points: `normalize_subnormal_boundary` in
  `crates/slicer-wasm-host/src/host.rs`, the typed `ConfigValue` reads in
  `crates/slicer-ir/src/slice_ir.rs`, the planner's config-map builder in
  `crates/slicer-scheduler/src/execution_plan.rs`, and the model loader
  (`crates/slicer-model-io/src/loader.rs`).

## Canonical ID Types (Normative)

All IDs below are stable for one slice command and must be deterministic across repeated runs with identical inputs/config.

Canonical ID aliases and their serialization are defined in
`crates/slicer-ir/src/entity_id.rs` and the shared WIT types in
`crates/slicer-schema/wit/deps/ir-types.wit`. The aliases are string IDs for
objects, modifiers, and modules, and integer IDs for surface, bridge,
overhang, and generic regions.

WIT bridge rule:

- WIT represents `object-id`/`region-id` as strings.
- Canonical host mapping is:
  - `ObjectId`: UUID string, passed through unchanged.
  - `RegionId`: decimal string serialization of `u64` with no leading zeros.
- Any non-canonical region-id string from a module is rejected as fatal contract error.

Bounds and overflow policy:

- `GlobalLayer.index` must be `< 100_000`; the host rejects plans above this
  budget (`MAX_LAYER_INDEX` and `ExecutionPlanError::LayerIndexBudgetExceeded`
  in `crates/slicer-scheduler/src/execution_plan.rs`, enforced by
  `build_execution_plan`).
- Region IDs are minted deterministically from a base ID plus a
  per-variant-chain hash (`paint_variant_region_id` in
  `crates/slicer-ir/src/region_id.rs`, re-exported through
  `slicer_core::algos::paint_segmentation`) or a stride/hash combination for
  modifier sub-regions (`modifier_sub_region_id` in the same
  `crates/slicer-ir/src/region_id.rs`, called by `region_partition.rs` in
  `crates/slicer-runtime/src/`); IDs must not be reused for different
  geometry within a single slice. Modules must not mint region ids: every
  namespace definition, encode, and decode lives in
  `crates/slicer-ir/src/region_id.rs`, and guests only ever receive ids the
  host minted.
- ID collisions are fatal contract errors.

Tested boundaries (property charter
[`H-IDS`](testing/properties.md#h-ids)): `LayerEntityIdGen::new` starts at `1`, allocates
strictly monotonically, and never returns the reserved `0` sentinel — for a bounded number of
allocations, far below `u64::MAX`; allocation exhaustion is not exercised by looping to the
limit. For modifier sub-regions, with `S = MODIFIER_VARIANT_REGION_ID_STRIDE` and `B = 2^63`,
`modifier_sub_region_id_fits(parent)` is exactly `parent·S + (S-1) < B-1`, so the documented
worst-case payload fits iff `parent ≤ floor((B - S - 1)/S)`. Beyond that limit `fits` returns
`false` and minting asserts (the assertion text is observed deterministically by
`ir_id_parent_and_sentinel_rejections` in `crates/slicer-ir/tests/property_ir_contracts.rs`).
Namespace membership is not provenance validation: `is_modifier_namespace_id` accepts any
high-bit-marked value except `MODIFIER_FOOTPRINT_REGION_ID`, so an arbitrary bit-marked id
decodes through `modifier_base_region_id` even though it was never minted. Distinct parents
cannot share an id for identical object/footprint inputs, but distinct inputs **can** collide
inside the bounded stride — no blanket injectivity or unequal-hash guarantee is claimed, and
runtime collision rejection remains the caller's obligation.

---

## IR 0 — MeshIR

**Produced by:** Host mesh loader  
**Consumed by:** PrePass stages (read-only via host-services API; never passed directly to modules)
**Current schema_version: 1.3.0** (authoritative source:
`CURRENT_MESH_IR_SCHEMA_VERSION` in `crates/slicer-ir/src/slice_ir.rs`; bumped
to 1.1.0 by packet 56b — populated `modifier_volumes` from
`Metadata/model_settings.config`). 1.1.0 → 1.2.0 was the activation-derived
minor bump for the typed `ModifierVolume.kind` field (`ModifierKind`): it
preserves the recorded major, increments the recorded minor, and resets the
patch to zero; legacy pre-1.2.0 payloads deserialize one-way — their
subtype-string classification maps onto the typed kind — while serialization
always emits the typed field.

The 1.2.0 → 1.3.0 bump (packet 11) adds the additive, `#[serde(default)]`
`ObjectMesh::model_rotation_z_deg: f64` field: the model-instance build-item
Z rotation in degrees, recorded at load time from the 3MF `<build><item>`
transform under canonical's producer rule (a Bambu Studio / OrcaSlicer-tagged
or `orca_published` 3MF keeps the rotation; third-party 3MFs and non-3MF
formats record `0.0`). The value is a record of a transform already baked into
the mesh vertices and is never re-applied to geometry. Because the field is
written on serialize and defaulted on deserialize, it changes the MeshIR wire
format and takes the additive semver-minor bump — the same kind of additive
field bump 1.1.0 → 1.2.0 carried. `world_z_extent` did not force the same bump
only because it landed before MeshIR v1.0.0 was released: it carries
`#[serde(skip_deserializing, default)]`, which skips only the deserialize
direction (it is still written on serialize), not because it is "never
serialized".

The `MeshIR`, `ObjectMesh`, `FacetPaintData`, and `PaintLayer` definitions are
in `crates/slicer-ir/src/slice_ir.rs`. `MeshIR` carries the object list and
build volume; `ObjectMesh` carries mesh, transform, object config, modifier
volumes, optional paint data, and the cached world-space Z extent. Paint layers
remain parallel to the mesh triangles, with `None` meaning unpainted.

### Loader validation contract (packet `rust-audit-remediation_07_mesh-input-hardening`)

`IndexedTriangleSet` keeps its plain-struct contract — both serde derives, `Default`, the field
order and the field names are unchanged, and the literal `IndexedTriangleSet { vertices, indices }`
still constructs — so validation is opt-in: `IndexedTriangleSet::try_new` and
`IndexedTriangleSet::validate` (`crates/slicer-ir/src/slice_ir.rs`) both delegate to
`slicer_ir::validate_mesh` (`crates/slicer-ir/src/validation.rs`), the single owner. The validator
rejects a mesh whose index table is not a triangle multiple
(`MeshValidationError::IndexCountNotTriangleMultiple { len }`), rejects any index outside the
vertex table (`IndexOutOfRange { triangle, index, vertex_count }`), and rejects any vertex with a
non-finite coordinate (`NonFiniteVertex { index }`), in that order; an empty set is valid.

**The loader rejects; the slicer skips.** Every `slicer-model-io` loader gates the set it produces
through the validator before it becomes an `ObjectMesh`: an invalid mesh aborts the load as
`ModelLoadError::Mesh(MeshValidationError)`, and the loader never drops the offending face, because
`FacetPaintData.layers` is positionally aligned with facets. The slicer side stays total instead:
`slicer_core::slice_mesh_ex` and `slicer_helpers::split_connected_components` skip a triangle whose
indices are not all in range, and `slice_mesh_ex` returns exactly `zs.len()` layers either way.

3MF archive reads are bounded by `slicer_model_io::ModelLoadLimits`
(`crates/slicer-model-io/src/limits.rs`), carried by `ModelLoadOptions` into
`load_model_with_options`: `max_3mf_member_bytes` defaults to 512 MiB per member and
`max_3mf_total_bytes` to 1 GiB accumulated per load, both in uncompressed bytes, and `0` and
`usize::MAX` are not "unlimited" (`ModelLoadError::InvalidLoadOptions`, checked before format
detection). Exceeding a cap is `ModelLoadError::ThreeMfMemberTooLarge { member, byte_len, limit }`;
the sidecar, project-settings, project-classification and layer-range reads enforce the same caps
through crate-private `*_with_limits` seams.

No `MeshIR` field is added, removed or retyped by this contract, so
`CURRENT_MESH_IR_SCHEMA_VERSION` is unchanged and no WIT world changes; `try_new`, `validate`,
`MeshValidationError`, `sort_slice_planes` and `SlicePlaneError` are host-only Rust surface.

### ObjectId derivation (reproducibility contract)

`ObjectId` is minted **only** by `path_object_id` in
`crates/slicer-model-io/src/loader.rs`, as:

```text
uuid5(NS_X500, "<file basename>#<per-file object index>")
```

e.g. `uuid5(NS_X500, "cube.stl#0")`. The 16 namespace bytes are RFC 4122's
**X.500** namespace (`6ba7b814-9dad-11d1-80b4-00c04fd430c8`), **not** the OID
namespace (`6ba7b812-…`). The source's local constant was historically named
`NS_OID`; that name is a misnomer and does not change the bytes or the minted
ids. `H-IO-ID` (`docs/testing/properties.md#h-io-id`) pins this with an
independent `Uuid::new_v5` oracle plus a control that rejects the OID
substitution. STL and OBJ always yield index `0`; a 3MF yields one id per build
item, indexed in document order.

**The key is the basename, never the absolute path.** This is a hard requirement,
not an implementation detail: the id is emitted into shipped G-code as the
`; object_height:<id> = <mm>` config-dump comment, so keying on the absolute path
made G-code **byte-different on every machine and every checkout location**, and
committed goldens only reproduced on the checkout that recorded them. Basename
keying makes ids — and therefore G-code — reproducible across machines, across
checkouts, and across a user moving the model file.

Consequences to respect when changing this:

- **Renaming a model file changes its object ids.** That is intended and
  documented; ids are a function of the name the user gave the file.
- **Two *distinct* files sharing a basename in one job collide.** That is refused
  at load, not silently merged — `slicer_model_io::check_basename_collisions`
  returns `ModelLoadError::DuplicateInputBasename` naming both full paths. There
  is no multi-input job today (`pnp_cli slice` takes exactly one `--model`), so
  this guard currently has no production call site; wire it into whatever future
  code collects several model inputs into one `MeshIR`.
- **Nothing persists an `ObjectId` across runs.** No cache, database, or sidecar
  is keyed on it, so the derivation can be changed without invalidating on-disk
  artifacts. `write_3mf` / `write_obj` embed it only as a cosmetic display name
  and never read it back — `load_model` always re-derives.

Regression coverage: `object_id_is_identical_across_different_absolute_directories`
and `object_id_is_the_documented_basename_uuid5` in
`crates/slicer-model-io/tests/model_loader_tdd.rs`, plus the generated
`H-IO-ID` property (`docs/testing/properties.md#h-io-id`). The property's
distinct-id assertions are **bounded-domain observations**, not a uuid5
injectivity theorem: it never claims unequal ids for arbitrary inputs.

### Shared geometry types

`BoundingBox2` is defined in `crates/slicer-ir/src/slice_ir.rs` and is a
2D axis-aligned, inclusive spatial pre-filter in native 100 nm units. It is
computed at harvest time and is not serialized.

### 3MF paint-metadata extraction

The host 3MF loader (`parse_3mf_model_xml` in
`crates/slicer-model-io/src/loader.rs`) recognizes four
paint attributes on `<triangle>` elements in 3MF model XML. Each attribute
maps to one or more `PaintSemantic` layers via the TriangleSelector hex-encoded
state values described below.

#### TriangleSelector hex-encoded state values

The attribute string is decoded as a whole-facet state value:

- Empty string (attribute present but empty) → state 0 (unpainted; treated as `None`).
- Single hex character:
  - `"4"` → state 1
  - `"8"` → state 2
- Two hex characters (encoded as `byte = nibble_high << 4 | nibble_low`):
  - `"0C"` → state 3, `"1C"` → state 4, `"2C"` → state 5, … up to `"DC"` → state 16.
- Strings longer than two characters represent subdivision: a hex-encoded
  recursive tree of sub-triangle states. Packet 50a added the decoder.
  The dominant state across the sub-tree is stamped onto `facet_values[i]`;
  per-leaf 3D triangle geometry for subdivided facets is captured in
  `PaintLayer.strokes` (see "Stroke geometry" below). The tree walker
  enforces a depth guard of **64 recursion levels**; malformed trees
  exceeding this depth are rejected with `ModelLoadError::PaintMetadata`
  containing `"exceeds maximum depth"` (prevents stack overflow on
  pathological input).

Leaf states 0-2 are stored in the leaf nibble. `0b11` there means one more
nibble holding `state - 3`, and `0xF` in that nibble means a second one holding
`state - 18`, matching canonical `TriangleSelector::deserialize`
(`TriangleSelector.cpp`).

#### Channel decode contracts

| 3MF attribute | Valid states | `PaintSemantic` mapping |
|---|---|---|
| `paint_fuzzy_skin` | 1 only | state 1 → `PaintValue::Flag(true)` (`PaintSemantic::FuzzySkin`) |
| `paint_supports` | 1, 2 | state 1 → `PaintSemantic::SupportEnforcer`; state 2 → `PaintSemantic::SupportBlocker` |
| `paint_seam` | 1, 2 | state 1 → `PaintSemantic::Custom("seam_enforcer")`; state 2 → `PaintSemantic::Custom("seam_blocker")` |
| `paint_color` | 1–32 | state N → `PaintValue::ToolIndex(N-1)` (`PaintSemantic::Material`) |

Channel-specific constraints:

- `paint_fuzzy_skin`: only state 1 is valid; any other state is rejected with `ModelLoadError::PaintMetadata`.
- `paint_supports`: only states 1 and 2 are valid; any other state is rejected.
- `paint_seam`: only states 1 and 2 are valid; any other state is rejected.
- `paint_color`: states 1–32 are valid (extruder indices), matching canonical `EnforcerBlockerType::ExtruderMax` (`TriangleSelector.hpp`). A facet, or any leaf of a subdivided facet, above 32 is rejected. Subdivision strings (longer than two characters) are **parsed, not rejected**: `decode_paint_hex_state` walks the TriangleSelector tree and returns the dominant leaf state, with equally common states resolving to the lowest. **ToolIndex encoding (Packet 50b):** OrcaSlicer encodes 1-based nibble states in 3MF; the loader adjusts to 0-based on commit, so the IR is uniformly 0-indexed (`ToolIndex(0..=31)`).

#### Multiple layers

`paint_supports` can produce up to two `PaintLayer` entries
(`SupportEnforcer` + `SupportBlocker`).
`paint_seam` can produce up to two `PaintLayer` entries
(`Custom("seam_enforcer")` + `Custom("seam_blocker")`).
All other channels produce at most one layer.

#### Stroke geometry (packet 50a)

`PaintLayer.strokes` is populated **only for subdivided facets**. Whole-facet
attributes (single-character or two-character state strings) produce no stroke
geometry — only a `facet_values[i]` entry — because the entire triangle carries
one paint value and 3D stroke geometry would be redundant.

`PaintStroke.triangles` carries world-space sub-triangle geometry as
millimeter `Point3` values (the loader reads the 3MF document's millimetre
coordinates directly into `Point3 { x, y, z }` — see
`decode_strokes_for_channel` in `crates/slicer-model-io/src/loader.rs`).
The dominant state for a subdivided facet is determined by leaf-area
majority across the decoded sub-tree and written into `facet_values[i]`.
Downstream stages may consume either source: `PrePass::Slice` reads
`facet_values` for whole-triangle paint decisions; a `PrePass::SliceTransform`
module may consult `strokes` when sub-facet boundary accuracy matters.

`PaintSemantic`, `PaintValue`, and `PaintStroke` are defined in
`crates/slicer-ir/src/slice_ir.rs`. `PaintSemantic::Custom` is preserved as an
opaque string; the IR does not impose a module-id/name format. `PaintValue`
supports flag, scalar, tool-index, and custom string values. A `PaintStroke`
carries world-space sub-triangle geometry plus its semantic and value.

#### PaintSemantic key registry (Normative)

`PaintSemantic` names why a facet or stroke is painted, and its snake_case
wire key has exactly one owner: `BUILTIN_PAINT_SEMANTIC_KEYS` in
`crates/slicer-ir/src/paint_wire.rs` — four rows in declaration order,
`("material", Material)`, `("fuzzy_skin", FuzzySkin)`,
`("support_enforcer", SupportEnforcer)`, `("support_blocker", SupportBlocker)`.
`PaintSemantic::key()` returns the row string for a built-in and the payload
verbatim for a community `Custom`; `PaintSemantic::from_builtin_key` accepts
only those four spellings, so a hyphenated, PascalCase or upper-case spelling
is never an alias. Every in-tree mapping site — host marshal views, scheduler
config namespaces, runtime `paint_config:` keys, region-mapping chain names,
the tree-support-planner consumer — routes through `key()` /
`from_builtin_key`; no site restates the spelling.

`PaintSemantic::custom(name)` rejects a name that collides with a built-in key
with `CustomSemanticError` (the name echoes the input, `collides_with` names
the registry key), so a `Custom` can never impersonate a built-in; community
names stay opaque and cross verbatim. `Deserialize` is hand-written and
applies the same rule: decoding a payload whose `Custom` name collides fails,
while a community name decodes unchanged, so serializing then decoding a
hand-built colliding `Custom` round-trips to an error. Pinned by
`crates/slicer-ir/tests/paint_semantic_keys_tdd.rs`.

#### `PaintValue` Eq+Hash invariant (Normative — Packet 91)

`PaintValue` derives `Eq` + `Hash` so it can be used as a `HashMap` key
and as a `RegionKey.variant_chain` element. `Scalar(f32)` is hashed via
`to_bits()`; `Custom(String)` via its String contents; `Flag` and
`ToolIndex` use discriminant + value hashing. This makes the previous
`HashablePaintValue` wrapper (formerly in `paint_segmentation.rs`)
obsolete — code keying `HashMap<PaintValue, _>` directly is the
canonical pattern post-Packet 91. The same `to_bits()` portability
caveat as `ResolvedConfig` applies.

#### `PaintValue::Custom` on module outputs (Normative)

The WIT `paint-value` variant carries `flag`, `scalar` and `tool-index` only.
A module output holding `PaintValue::Custom` is a fatal
`ModuleError { code: 12, fatal: true }`, identically for WASM and native
(integrated) modules. `crates/slicer-sdk/src/paint_wire.rs` is the single owner
of the rule.

| Output | Where the value sits | Message |
|---|---|---|
| seam plan, support plan | entry `variant_chain` | `custom paint values cannot cross the WIT boundary as variant-chain identity` |
| slice postprocess (`set_polygons`, `set_path_z`, `set_segment_annotations`) | `RegionKey.variant_chain` | same |
| slice postprocess (`set_segment_annotations`) | annotation values | `custom paint values cannot cross the WIT boundary as segment annotations` |
| finalization entity pushes (`push_entity_to_layer`, `push_entity_with_priority`, `insert_entity_at`) | `RegionKey.variant_chain` | `custom paint values cannot cross the WIT boundary as variant-chain identity` |
| perimeter, infill and support output | region origin (`begin_region`) of an emitted item | same |
| wall loops, including reordered ones | `WallFeatureFlags::custom` | `custom paint values cannot cross the WIT boundary as wall feature flags` |

A `begin_region` call that no emitted item uses converts nothing and is not an
error. The error takes precedence over the module's own `Result`, except for
`Layer::Support`, whose output is drained only after `Ok`. `Flag`, `Scalar` and
`ToolIndex` cross unchanged. The preparation capability transport
(`preparation-paint-value`) has a `custom` case and is lossless.

**Host-to-guest views.** The rule does not cover views the host hands to a
module; those degrade `Custom` to `ToolIndex(0)` on both legs. The single
owner of that degradation is `slicer_ir::paint_wire::degrade_paint_value`
(`crates/slicer-ir/src/paint_wire.rs`), and every host-to-guest view
delegates to it: WASM in `ir_to_wit_paint_value` and
`ir_to_wit_paint_value_view` (`crates/slicer-wasm-host/src/marshal/leaf.rs`),
native in `normalize_host_paint_value`
(`crates/slicer-wasm-host/src/marshal/native.rs`) — for slice and perimeter
regions (variant chain, segment annotations, wall feature flags), the
attached support plan and `SliceIR`, prior infill, finalization layer
entities, and the prepass seam-planning, region-segmentation,
support-geometry and support-analysis views. A module that echoes a view's
chain back therefore emits `ToolIndex(0)` on both legs. Pinned by
`crates/slicer-wasm-host/tests/contract/native_host_view_custom_paint_tdd.rs`.

`SlicePostprocessBuilder::set_segment_annotations` crossed both legs, but the
builder is retired with the Tier-2 `Layer::SlicePostProcess` stage (packet 60).
Segment annotations are host-authored by `PrePass::PaintSegmentation`; the
whole-print mutator output (`PrepassStageOutput::SlicePostProcess`) carries only
polygons, the optional un-compensated footprint, and path-Z updates. The
finalization `region-key`
carries the full `variant-chain` since
`slicer:finalization-layer-finalization@1.3.0`, in both directions.

`ModifierVolume`, `ModifierKind`, and `ConfigDelta` are defined in
`crates/slicer-ir/src/slice_ir.rs`. A modifier volume carries its ID, mesh,
sparse config delta, priority, and typed `ModifierKind` classification —
`ParameterModifier`, `NegativePart`, `SupportEnforcer`, or `SupportBlocker`.
`ConfigDelta` contains only explicit fields and never includes baked-in
defaults; its keys are registry-typed (see § "Modifier Resolution Contract").

### Modifier Resolution Contract

The full scope-resolution order is deterministic, from lowest to highest:

```text
global < object < layer range < modifier < paint semantic < tool
```

The row-5 resolver implements the typed global/object/modifier/paint/tool path.
Row 9 implements `layer range` in the same resolver (`ConfigScope::LayerRange`,
`resolve_scope_stack`'s `ResolutionTarget.layer_top_z` input): a range matching
the target's layer top Z contributes its typed values between the object and
modifier scopes. Membership is world-Z **half-open** `[min_z, max_z)`, evaluated
against the layer **top Z** (`GlobalLayer.z`), so a range's `max_z` is excluded
and catch-up layers inherit a range that covers their own top Z.
`LayerConfigRange::covers` is the single membership authority — the resolver and
the runtime region-mapping kernel both call it, so the two cannot disagree. Each
bound is compared as the smaller of its authored `f64` millimetre value and its
`f32` image, because both representations reach it: a layer top travels as an
`f32` (`GlobalLayer.z`, widened back) while callers may state the authored bound
directly. Narrowing is monotonic, so the adjusted upper bound is never greater
than its authored value and no top ordered at or above the authored `max_z` can
be admitted; the minimum also excludes the transported image of a top placed on
`max_z` (`f32(0.7)` is `0.69999998807…`, below its literal), while `f32(0.8)`
sits above its literal and the `f64` value is what excludes it. The lower bound
works symmetrically. Using each bound's own `f32` shape rather than a fixed
epsilon keeps a power-of-two bound (where the neighbouring `f32` gaps differ by
a factor of two) from excluding a genuinely interior layer.

The unavoidable consequence is that a bound lying *between* two `f32` values
cannot be honoured exactly: narrowing moves it by up to half a local `f32` ULP,
so a top within that distance of the bound — in either direction — resolves to
the bound rather than to its authored side. Where the authored bound is itself
representable (every ordinary print height) the rule is exact in both
representations; the band only matters for a bound that is not.

A range whose `layer_height` is finite but non-positive is a named
`LayerRangeLoadError::InvalidLayerHeight` **load error**, never a range that
silently contributes its other values while the profile skips the unusable
height. Non-finite `layer_height` text is rejected one step earlier as a
`ConfigIngestionError::TypeMismatch` while the authored string is typed.

Overlapping `layer_height` ranges compose by **earlier-starting** retention:
their authored world-space endpoints are translated to the object-local profile
axis by subtracting the global highest raft top resolved from all object configs.
The fixed first-layer interval represents world Z
`[raft_offset, raft_offset + first_layer_height)` and retains against shifted
ranges; ranges ending at or below local zero are skipped and starts are clamped
to local zero. The guest adds the same global raft offset to every object.
Ranges sort by `(min_z, max_z, source_index)`, the fixed first-layer interval is
retained first, and each later range's low edge is **trimmed** to the last
retained high, so an earlier range keeps the overlap. Uncovered intervals are
**gap**-filled from the resolved object base height. Overlapping ranges that
state the same `non-layer_height` key with conflicting typed values produce a
`LayerRangeLoadError::ConflictingOverlap` **load error** before either
resolution entry point runs; equal values may overlap. Row 9 owns and verifies
this layer-range overlap handling.

Modifier deltas that are available to the row-5 path are merged deterministically
during planning:

1. Start with global defaults.
2. Apply object config.
3. Apply matching modifiers in priority-ascending order, last writer wins
   (`stamp_modifier_sub_region_configs` in
   `crates/slicer-core/src/algos/region_mapping.rs`; a stable priority sort
   with first-loaded tie ownership). There is no separate `load_order` concept.
4. Apply paint-semantic overlays (`paint_config:`) on top.
5. Apply the resolved tool overlay last.

Modifier deltas reaching this path are registry-typed (ADR-0070): every key a
modifier states is admitted through the config schema registry — type-checked,
bounds-checked, and subject to ADR-0069 scope admission
(`ResolutionError::ScopeDenied` on a denied key/scope) — rather than copied
verbatim into the region config. The modifier's routing classification is the
typed `ModifierVolume.kind` field, not a `config_delta` string.

For the same key, the last applied value wins. If a later overlay omits a key,
the previously resolved value remains unchanged (no implicit reset).

Worked example (deterministic):

- Global `sparse_infill_density = 20` (percent)
- Object config `sparse_infill_density = 25`
- Modifier A (`priority=20`) sets `sparse_infill_density = 30`
- Modifier B (`priority=10`) sets `sparse_infill_density = 15`
- Effective result: B (priority 10) applies first, then A (priority 20)
  wins: `sparse_infill_density = 30`.

For equal modifier priorities, the resolver's stable input order breaks the
tie; equal priorities are not themselves an error.

### `ObjectMesh` Assembly Contract (Normative — Packet 75)

All `ObjectMesh` instances produced by the model loader are constructed via
`slicer_model_io::loader::assemble_object(id, mesh, config, modifier_volumes, paint_data)`
(`crates/slicer-model-io/src/loader.rs`). The argument order above is the real
signature; an earlier revision of this section listed the arguments in an
illustrative order that did not match the function.

Producers that route through this single entry point:

- the STL, OBJ and 3MF paths in `load_model` (3MF once per build item);
- `load_scad_model` (`crates/slicer-model-io/src/loader.rs`), which assembles the
  one mesh returned by the strict SCAD adapter with an empty `ObjectConfig`, no
  modifier volumes and no paint data — SCAD colors and `group()`s never become
  tools, materials or paint;
- the `mesh convert` split-to-objects re-assembly.

`assemble_object` computes `world_z_extent` from the mesh
and applies the object's identity transform. For single-component models that
reuse a parent extent during convert's split re-assembly the recompute
is identical under identity transform (locked by AC-4.3 regression in
packet 75). Z-extent logic is centralised here; the convert path's separate
`compute_z_extent_for_component` was deleted in Packet 75 rather than left as a
second implementation. The `assemble_object` symbol (`crates/slicer-model-io/src/loader.rs`)
was promoted from `pub(crate)` to `pub` in Packet 81 to support the CLI's
`helpers_cmd.rs` move into `pnp-cli`.

One pre-existing producer does **not** use this seam: the STEP importer
(`crates/slicer-helpers/src/import/step.rs`) builds its `ObjectMesh` inline with a
`step_import_object_id` id. It is outside the model-loader contract and is not a precedent for
new loaders.

### `ObjectConfig.data` Population (Normative — Packet 67)

`ObjectConfig.data: HashMap<String, ConfigValue>` is populated during
3MF model loading from object-scoped sidecar metadata. The loader uses a
hand-written, non-data-driven allowlist from each `<object>`'s `<metadata>`
block and seeds admitted keys into the host's `config_source` via the
`object_config:<id>:<key>` pattern documented in §"Config Key Namespaces" of
this document. This is what makes user-specified per-object metadata from 3MF
files reach `RegionMapping` and downstream consumers.

The complete admitted object-level key list is:

- Existing keys: `extruder`, `enable_support`, `support_type`.
- Integer keys: `wall_loops`, `top_shell_layers`, `bottom_shell_layers`,
  `raft_layers`, `support_interface_top_layers`,
  `support_interface_bottom_layers`.
- Rebasing integer keys: `support_filament`,
  `support_interface_filament`.
- Float keys: `layer_height`, `brim_width`, `support_threshold_angle`,
  `support_top_z_distance`.
- String keys: `seam_position`, `sparse_infill_density`,
  `sparse_infill_pattern`, `brim_type`, `fuzzy_skin`.

The 17 admitted Packet 172 additions are the six ordinary integer keys, two
rebasing integer keys, four float keys, and five string keys above. Orca's
`support_filament` and `support_interface_filament` values are 1-indexed and
are rebased to 0-indexed values at load time; raw `0` remains `0`. The existing
`extruder` selector follows the same rebase convention. For
`sparse_infill_density`, a percentage such as `20%` remains a raw
`ConfigValue::String`, while a numeric non-percentage value is a
`ConfigValue::Float`. Unknown object keys are dropped after one debug log per
key; they are not silently accepted or inserted untyped.

### Host-Local Sidecar Types (Normative — Packet 56)

The 3MF sidecar parser at
`crates/slicer-model-io/src/sidecar.rs::parse_3mf_sidecar` produces
host-local types that are NEVER exposed at the WIT boundary or in any
IR contract. They exist to thread per-part metadata from
`Metadata/model_settings.config` through `resolve_object` to
downstream consumers (packets 56b/56c/67).

`PartSubtype`, `PartSidecarInfo`, `ObjectSidecarInfo`, and `ParsedSidecar` are
host-local types defined in `crates/slicer-model-io/src/sidecar.rs`. They are
not IR or WIT types. `ParsedSidecar.objects` is keyed by object ID; each object
contains part metadata keyed by part ID plus object-scoped metadata.

Behaviour:

- **Missing sidecar:** `Metadata/model_settings.config` absent from the
  archive ⇒ empty `ParsedSidecar` returned silently (no warning).
- **Malformed XML:** parser returns an empty `ParsedSidecar` and emits
  `log::warn!` on the `slicer_model_io::sidecar` target containing the
  substring `"treating all parts as normal_part"`. `load_model` still
  returns `Ok(MeshIR)`; failure is non-fatal.
- **Unknown subtype attribute:** downgraded to `PartSubtype::NormalPart`
  with `log::warn!`.

Parser plumbing: `parse_3mf_sidecar(&mut zip)` is invoked inside
`load_3mf` before the `ZipArchive` is dropped. `ParsedSidecar.objects` is
threaded through `parse_3mf_model_xml` to `resolve_object` for part routing;
`plate_metadata` is parsed into the host-local result but is not currently
stamped into `MeshIR` by that loader path.

### `ModifierVolume.config_delta` Sources (Normative — Packets 56b, 67, 68, 185)

`ModifierVolume.config_delta.fields` can be populated from two
distinct sidecar sources in a single 3MF file:

1. **Part-level `<metadata>`** inside a `<part>` element — every part metadata
   key is copied through the loader's string-to-`ConfigValue` coercion, with
   `extruder` rebased to zero-based indexing and `sparse_infill_density`
   parsed as a density when valid. Invalid special values are warned about and
   skipped.
2. **Object-level `<metadata>`** at the `<object>` scope (Packet 67) —
   routed to every `modifier_volume` belonging to that object and governed by
   the complete object-level allowlist above. This object-level list is
   separate from the part-level allowlist and does not widen it.

Kind-based exclusion (Packet 68, retyped by the config-scope-resolution
typed-modifier-kind packet): modifier volumes whose `kind` is
`ModifierKind::SupportEnforcer` or `ModifierKind::SupportBlocker` are
entirely SKIPPED during config stamping for OrcaSlicer parity — canonical
`PrintApply.cpp` skips these volumes when applying per-volume config
overrides. Their semantics are exercised via
`PaintSemantic::SupportEnforcer` / `PaintSemantic::SupportBlocker`
instead, never via `PaintValue::ToolIndex` — see also the
"Support semantics use Flag, never ToolIndex" constraint in IR 4.

`ConfigDelta` semantics:

- Sparse — only explicitly set fields. No baked-in defaults. Modifier deltas
  are registry-typed (ADR-0070): every key is admitted through the config
  schema registry like any other scope.
- `priority` (deterministic ordering hint, by kind):
  `ParameterModifier = 0`, `NegativePart = 100`, `SupportEnforcer = 200`,
  `SupportBlocker = 300`. Consumers may ignore and apply their own ordering.
- `kind`: every `ModifierVolume` carries its classification as the typed
  `ModifierVolume.kind` field across the IR seam (ADR-0070). For 3MF-sourced
  volumes the kind is classified at load time from the part subtype, and the
  volume applies only to features of its parent object, not the whole plate.

### Canonical region-id parser (host-only — Packet 75)

The decimal-`u64` parser `parse_canonical_region_id` lives in
`crates/slicer-wasm-host/src/host.rs` and is the SOLE host validator for
the canonical region-id string format (decimal `u64` with no leading
zeros, no other whitespace or punctuation). It is not part of the
public SDK and must NOT be called by modules. Packet 75 deduplicated
the prior copies and made it `pub(crate)` in one place — any new
caller must call this symbol rather than re-implementing the parse.
Besides spelling, it also enforces namespace range: after the
round-trip spelling check it calls `slicer_ir::validate_guest_region_id`
(`crates/slicer-ir/src/region_id.rs`), which rejects `u64::MAX` — the
host's `MODIFIER_FOOTPRINT_REGION_ID` staging marker, the one value no
guest may supply (packet `rust-audit-remediation_10_transform-and-coord-ssot`).
The parser remains the sole host validator; the namespace rule itself is
owned by the slicer-ir module.

## IR 2 — SurfaceClassificationIR

**Stage:** Output of `PrePass::MeshAnalysis`  
**Lifetime:** Blackboard (immutable after PrePass)  
**Current schema_version: 2.0.0** (Bumped from 1.3.0 to 2.0.0 by packet 243 — major: the host-only `overhang_quartile_polygons` and `prev_layer_boundaries` maps changed from `HashMap<u32, Vec<…>>` to `HashMap<ObjectId, HashMap<u32, Vec<…>>>`, now keyed by object id first, then global layer index. Previously bumped to 1.3.0 by packet 193 — additive `prev_layer_boundaries` map, keyed by GLOBAL layer index exactly as `overhang_quartile_polygons`. Previously bumped to 1.2.0 by packet 106 — `OverhangRegion` gains `xy_footprint`, new type `QuartileBand`, and new field `overhang_quartile_polygons` on `SurfaceClassificationIR`. Previously bumped to 1.1.0 by packet 36 — new struct `BridgeRegion` and field `bridge_regions: Vec<BridgeRegion>` on `SurfaceClassificationIR`.)

`SurfaceClassificationIR` is defined in `crates/slicer-ir/src/slice_ir.rs`.
It contains per-object surface data plus the host-only
`overhang_areas`, `overhang_quartile_polygons` and `prev_layer_boundaries`
maps, all keyed by object id first, then global layer index (nested maps
`HashMap<ObjectId, HashMap<u32, Vec<…>>>`) and defaulting to empty maps, plus
the producer-resolved `overhang_band_width_mm` scalar.

All three maps are keyed by object id first, then global layer index.

**Consumer note (packet 107, revised by ticket 142):** since ticket 142 the
overhang annotation builtin publishes the unsupported area in `overhang_areas`
and the predecessor in `prev_layer_boundaries`, and leaves the legacy
`overhang_quartile_polygons` partition empty. `SliceRegionView::overhang_areas()`
is clipped from `overhang_areas`; the quartile is derived per vertex from the
signed distance to `prev_layer_boundary` and the producer's
`overhang_band_width_mm` (`crates/slicer-core/src/perimeter_utils.rs`,
`overhang_quartile_from_distance`). Per-vertex propagation onto
`Point3WithWidth.overhang_quartile` is wired on **both** perimeter paths —
classic-perimeters (packets 104/107, closing T-024/T-077) and
arachne-perimeters (packet 148); the former propagation gap closed 2026-07-03,
and ticket 142 moved the source from band polygons to the distance bucket.

**Support-eligibility derivation (packet 237):** `OverhangRegion::needs_support`
is no longer hardcoded `true`. The producer `classify_object`
(`crates/slicer-core/src/algos/mesh_analysis.rs`) derives it per overhang region
from XY-footprint overlap: it projects the object's overhang facets into an
`xy_footprint` and the non-overhang facet regions into `region_polygons`, then
tests `footprints_overlap(&region_polygons, &xy_footprint)`. When the projected
region polygons are degenerate (empty), it conservatively retains eligibility as
long as there are non-overhang facets and a non-empty footprint. On the consumer
side, `SliceRegionView::derive_needs_support(Option<&SurfaceClassificationIR>)`
(`crates/slicer-sdk/src/views.rs`) derives a region's eligibility by
intersecting the region's `polygons` against the object's `OverhangRegion`
`xy_footprint` set — `false` requires at least one non-empty footprint and all
non-empty footprints to be disjoint; missing classification (`None`, or no
per-object entry), an empty `overhang_regions` list, or only empty footprints
yields the conservative `true`.
Both marshal legs deliver the derived value: the native leg calls
`set_needs_support(derive_needs_support(input.surface_classification))` and the
inbound leg sets `needs_support: derive_needs_support(surface_classification)`
(`crates/slicer-wasm-host/src/marshal/native.rs` and `in_.rs`).
`Default::default()` intentionally keeps `true` for legacy fixtures.

`ObjectSurfaceData`, `FacetClass`, `SurfaceGroup`, `BridgeRegion`,
`OverhangRegion`, and `QuartileBand` are defined in
`crates/slicer-ir/src/slice_ir.rs`. Facet classifications remain parallel to
the object mesh; bridge and overhang regions carry their facet IDs and derived
geometry, while each quartile band carries a quartile number and polygons.

---

## IR 3 — LayerPlanIR

**Stage:** Output of `PrePass::LayerPlanning`  
**Lifetime:** Blackboard (immutable after PrePass)  
**Critical:** This is the authoritative Z-plane sequence. Every downstream stage derives its Z from here.

**Current schema_version: 1.0.0** (authoritative source: `CURRENT_LAYER_PLAN_IR_SCHEMA_VERSION` in `crates/slicer-ir/src/slice_ir.rs`).

`LayerPlanIR`, `GlobalLayer`, `ActiveRegion`, `NonPlanarShellRef`,
`ObjectLayerRef`, `WallGenerator`, and `SupportType` are defined in
`crates/slicer-ir/src/slice_ir.rs`. `LayerPlanIR.global_layers` is the
authoritative global Z sequence; each active region carries its resolved
config, effective height, optional non-planar shell, catch-up state, and tool
index.

### Print top vs sample plane

`GlobalLayer.z` is the layer's **print top** (`hi + zmin`). It is also the Z in
the emitted G-code, and every downstream consumer (exact-Z validation, support
plan Z, layer-range resolution) uses it unchanged.

The plane at which that layer's cross-section is sampled is **not** `z`: it is
the band midpoint `layer_sample_plane_z(z, effective_layer_height) = z − 0.5 ×
effective_layer_height`, i.e. `0.5 × (lo + hi)` — canonical `compute_slice_z`
(`PrintObjectSlice.cpp`) for the same layer. `PrePass::Slice` uses that plane
for the object and for every modifier volume, and the layer planner keeps a
layer while its midpoint is below the object height (canonical
`generate_object_layers`, `Slicing.cpp`), so a top may legitimately overshoot
the object by up to half a layer. A hand-built layer plan that leaves
`effective_layer_height` at zero falls back to the print top.

`LayerProposal.z` (`layer-proposal.z: f32`) is narrowed from the planner's `f64`
plane exactly once per emitted proposal, while plane dedup and row matching are
`f64`, so a 1e-6 mm tolerance never falls below `f32` resolution on tall prints.

### `ResolvedConfig`

The fully resolved, typed config for one region at one layer. Generated by
merging: global config → object config → modifier config. The merge is
ordered and deterministic, last writer wins per key, and a modifier delta only
affects the keys it explicitly provides; see § "Modifier Resolution Contract"
for how modifiers resolve. `Option<T>` fields are contributed by optional
modules and are `None` when the module is disabled.

**The field list is not reproduced here.** `ResolvedConfig` is generated by the
`declare_resolved_config!` macro invocation in
`crates/slicer-ir/src/resolved_config.rs`, which is the authoritative list of
fields, types, defaults, and per-field extractors. For the config **keys** those
fields bind to — including host-only keys and namespaced module keys — see
`15_config_keys_reference.md`.

Field-shape rules that the macro invocation does not state, and that a reader
must know:

- **`layer_height` and `initial_layer_print_height` are `f64`, deliberately — not
  `f32`.** They feed the layer-Z formula (`z = n * layer_height`). An `f32`
  round-trip re-taints the value and drifts onto an adjacent float at roughly
  every 10th layer, which misses STL vertices stored as `f32(mm_value)` and
  breaks `classify_vertex`'s exact `f32 ==` plane test. Other millimeter fields
  are `f32`.
- **`top_shell_layers` / `bottom_shell_layers` default to 3, which deviates from
  OrcaSlicer's 4** (packet 35). `PrePass::RegionMapping` sets them per region;
  they can be overridden per object or per paint semantic.
- **The four typed `*_fill_holder` fields plus the
  `internal_solid_fill_holder` extension key select claim holders, not values.**
  Each names the module holding the corresponding fill-role claim for the
  region (default `"rectilinear-infill"`). `internal_solid_fill_holder` is a
  `HOST_RUNTIME_KEYS` extension read via
  `ResolvedConfig::internal_solid_fill_holder()` (ADR-0076). The claim↔key
  mapping is in `03_wit_and_manifest.md` § "Known claim IDs"; resolution is in
  `04_host_scheduler.md` § "Claim Resolution".
- **`extensions: BTreeMap<String, ConfigValue>` carries keys without fixed
  fields**, including registry-declared host runtime keys and keys contributed
  by modules outside the current fixed-field schema snapshot. Declared keys
  receive normal registry validation, defaults, and scope resolution before
  interning; this map is not a bypass for those rules. It round-trips without
  corrupting config. It was migrated from `HashMap` to
  `BTreeMap` in Packet 91 so `ResolvedConfig` can derive `Hash`; deterministic
  iteration order is the upside. The `Hash` impl hashes `f32` fields via
  `to_bits()`, which is consistent within one process.

### Phase B automatic-value expansion (Normative)

Config-only automatic values are expanded by `slicer_config::expand_automatic_values`
after each applicable scope merge (global/default, object, tool, paint-semantic)
and before `RegionMapIR` interning (`RegionMapIR::intern_config`) or module
`ConfigView` delivery. Covered placeholders — `line_width = 0`,
`support_line_width = 0`, percent-authored values whose registry `base_key`
names a scope-resolved absolute base (including the four `overhang_*_speed`
percent forms over `outer_wall_speed`), `support_interface_bottom_layers = -1`,
and `support_bottom_interface_spacing = -1` — never reach the interner or a
`ConfigView`: a successful expansion leaves no covered placeholder in the
target map, and a failed expansion commits nothing. Expansion is registry-driven
via `ExpansionContext` (global nozzle diameter plus per-tool absolute bases);
only `RegistryEntry.base_key`-typed percentages are expanded. Packet 10 retains
configured role speed `0` as an emitter-owned automatic value (see Phase C),
along with geometry-, layer-, flow-, or move-dependent `-1` sentinels, if
declared. `filament_max_volumetric_speed = 0` means the limit is unavailable;
it does not request derivation of the filament limit itself.

### Phase C per-move automatic-value resolution (Normative)

`filament_max_volumetric_speed` is a filament-scoped, registry-declared host
runtime key carried in `ResolvedConfig.extensions`, not a fixed serialized
field. `ResolvedConfig::filament_max_volumetric_speed` in
`crates/slicer-ir/src/resolved_config.rs` is a typed `Result<f64, String>`
accessor: absent means numeric `0.0`; Float, Int, or a finite numeric String is
accepted either as the scalar value or as the first element of a non-empty
List. Wrong types, empty Lists, non-finite values, and negative values are
rejected. Numeric-string parsing is specific to this accessor and does not
define a general config coercion rule. This scalar envelope is retained by
resolution; it is not indexed by tool number. Registry default is `0.0` and
minimum is `0`; zero is unavailable, not a Phase-B automatic filament limit.

A configured role speed of exactly zero selects the Phase-C fallback when
per-move width/flow and layer `height_delta` are available in
`DefaultGCodeEmitter::emit_gcode` (`crates/slicer-gcode/src/emit.rs`). The active
tool's resolved limit wins, with resolved global fallback when the tool config
is absent. A finite positive limit divided by finite positive
`width × height_delta × flow_factor` supplies the private automatic base in
mm/s. Normal shared factor clamping and mm/min conversion still apply; the
automatic path rejects non-finite factors, overflow, and a final rounded or
narrowed `F` that is non-finite or non-positive. Explicit positive configured
speeds intentionally remain uncapped by this volumetric fallback. This is
scope-limited formula/tool parity with canonical `GCode.cpp::GCode::_extrude`,
not full emitter parity: canonical separately caps explicit positive speeds.

[ADR-0072](adr/0072-context-aware-feedrate-resolution-preserves-factor-contract.md)
narrowly amends ADR-0052's resolver-body and direct-call mechanism: production
extrusion uses private move-context base selection and one shared host-side
factor clamp/conversion policy. The public context-free role/factor resolver
retains its signature and role-zero placeholder; factor carriers, replacement
and entity-factor fallback remain unchanged. `D-CSR10-ADR-0052-AMENDED` in
`docs/DEVIATION_LOG.md` registers this amendment, not a WIT or IR layout change.

Module `ConfigView` delivery is **always resolved and registry-complete**
(normative — resolved-config-view packet): the live binding path
(`bind_module_config_view` in `crates/slicer-scheduler/src/execution_plan.rs`)
binds each module's view from `ResolvedConfig::to_config_map()`, never from a
raw source map, so every declared key with a registry default or an authored
value is present with its effective value, and an undeclared key is absent
from the view by construction.

### Config Precedence Rules

When two sources assign the same key:

- `global < object < layer range < modifier < paint semantic < tool` (lowest to
  highest; modifier resolution itself is specified in § "Modifier Resolution
  Contract")
- Between overlapping modifiers, higher `priority` wins
- On equal modifier priority, first-loaded modifier wins

These rules are the single source of truth for runtime-free config resolution in `LayerPlanIR`.

`ResolvedObjectLayerConfig` is the host-side, exactly five-field record emitted
for layer planning: `object_id: String`, `object_height: f64`,
`layer_height: f64`, `first_layer_height: f64`, and
`support_raft_layers: u32`. It carries the resolved per-object planning inputs
without reintroducing a scoped key prefix across the WIT boundary.

### Config Float Handling (Normative)

Numeric config requirements:

- Host parses and stores config floats as finite `f64`.
- When consumed by `ResolvedConfig` `f32` fields, conversion must be explicit and clamped only by declared schema bounds.
- If a value cannot be represented without exceeding declared min/max after conversion, startup validation fails.

Reproducibility requirements:

- Config serialization/deserialization must preserve deterministic value selection for all keys affecting geometry.
- Equality for deterministic checks is done on the quantized scaled-int form where applicable, not raw JSON textual formatting.

### ResolvedConfig Hash invariant (Normative — Packet 91)

The declaration macro `declare_resolved_config!`
(`crates/slicer-ir/src/resolved_config.rs`) drives `ResolvedConfig`'s fields,
defaults, config-map conversion, and its `PartialEq`/`Eq`/`Hash`
implementations: the macro emits a `ConfigFieldCompare::config_eq` /
`config_hash` call for every declared field, so the identity covers every
declared typed field plus `extensions`, and a declared field whose type has
no `ConfigFieldCompare` impl is a compile error (E0277) at the expansion
site rather than a silently omitted field. Float-bearing field types compare
and hash via `to_bits()` rather than native float equality, so bitwise
equality keeps `a == b ⇒ hash(a) == hash(b)` coherent. This is required for
the Packet 91 interner that dedupes configs into `RegionMapIR.configs` via
linear scan keyed by `==`.

Portability caveat: hash output is consistent within one process but is
NOT portable across architectures with differing NaN bit patterns. Two
configs differing only in NaN payload bit pattern would compare unequal,
and their distinct bit patterns would be supplied to hashing, so they intern
as distinct entries. NaN is already a fatal validation error (see top of this
doc), so this is theoretical for real prints.

Tested (property charter [`H-CONFIG-INTERN`](testing/properties.md#h-config-intern)): the
canonical Postcard encoding of the whole `ResolvedConfig` is used as an equality oracle
independent of the generated `PartialEq`/`Hash`, and the property asserts
`actual_eq(a, b) == (representation(a) == representation(b))` plus the implication
`actual_eq(a, b) ⇒ hash(a) == hash(b)`. The premise that Postcard preserves scalar float bits
and ordered `BTreeMap` content is validated first on signed-zero, NaN-payload, option, list and
extension counterexamples. Unequal hashes are never required for unequal values, and no digest
is persisted. The generator varies the declared field roster
(`max_declared_mutations` roster indices per case), so a defect in any
declared field is in scope of the generator.

---

## IR 4 — RegionMapIR

**Stage:** Output of `PrePass::RegionMapping` (host-built-in)  
**Lifetime:** Blackboard (immutable after PrePass)  
**Current schema_version: 4.0.0** (`CURRENT_REGION_MAP_IR_SCHEMA_VERSION` in
`crates/slicer-ir/src/slice_ir.rs`). Prior
versions: 1.0.0 initial; 1.1.0 (Packet 51 — additive `paint_overrides` field on
`RegionPlan`); 2.0.0 (Packet 91 — `RegionPlan.config` is now a `ConfigId` interner
index, `RegionMapIR.configs` Vec added, `RegionKey.variant_chain` added); 3.0.0
(F-19 — `ResolvedConfig` is interned in `RegionMapIR.configs`, and
`ResolvedConfig.support_type` widened from the two-variant `Traditional` / `Tree`
enum to canonical's four-value `s_keys_map_SupportType` (`normal(auto)` /
`tree(auto)` / `normal(manual)` / `tree(manual)`), so the old tokens no longer
deserialize); 4.0.0 (`orca-feature-gaps_54` — ADR-0075: **major** because
`ResolvedConfig::filament_density` changed shape from the per-filament
`Vec<f64>` to the print-wide `Option<f64>` scalar, a breaking Postcard layout
change for every interned config and for `RegionPlan.paint_overrides` values.
The per-filament vector now lives on the tool tier and is read through
`config-view.for-tool`, never through this field. The same release adds
`ConfigView`'s per-tool / per-extruder child views and its
`ConfigTopology` carrier, which changes `ModuleInvocation.config_view`'s layout
when `RegionPlan.stage_modules` is non-empty).

`ResolvedConfig::filament_density` is the print-wide density scalar: `Some(d)`
when authored, `None` when not. `None` omits every weight output rather than
substituting a default density (`gcode_weight_grams` stays absent from progress
events), and canonical `Extruder::filament_density` (`Extruder.cpp`) reads
`filament_density.get_at(m_id)`, so a per-tool density is `tool_configs[t]`,
not this field.

The frozen **3.0.0** fixture
(`crates/slicer-ir/tests/fixtures/region_map_v3_0_0/`) is unchanged and still
decodes: `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs` reads the
bytes through `LegacyRegionMapIR` / `LegacyResolvedConfig` — which keep
`filament_density: Vec<f64>` — and lifts `first().copied()` into the scalar
before stamping `CURRENT_REGION_MAP_IR_SCHEMA_VERSION`. The fixture's own
`schema_version` stays 3.0.0; the in-memory map always reports the current
version. Round-tripping the current layout preserves `Some(1.27)` and `None`
(`current_layout_roundtrip_preserves_scalar_filament_density`).

`RegionMapIR`, `RegionKey`, `RegionPlan`, `ModuleInvocation`, and `ConfigId` are
defined in `crates/slicer-ir/src/slice_ir.rs`. `RegionMapIR.configs` is the
interned `ResolvedConfig` pool, `RegionPlan.config` is its per-plan index, and
`RegionKey.variant_chain` carries ordered paint variants. Use
`RegionMapIR::config_for` and `RegionMapIR::intern_config` rather than relying
on the internal pool layout.

The chain vector is the shared ascending `(priority, semantic name)` ordered
identity: RegionMapping emits it, paint composition emits the same vector, and
selection and exact-chain config lookup match it without re-sorting (ADR-0018's
2026-11-19 amendment; covered by
[`H-REGIONMAP`](testing/properties.md#h-regionmap)). Lexical paint-config
overlay precedence (§ Config Key Namespaces, tool overlay last) is a separate
rule that chain order does not change.

Packet 10 adds map content in existing `ResolvedConfig.extensions` values in
`RegionMapIR.configs` and `RegionPlan.paint_overrides`; it does not add a struct
field or change the persisted 3.0.0 layout. The independent pre-change 3.0.0
Postcard fixture remains an unchanged-layout regression oracle, deserialized
directly by tests with the existing dev-only Postcard dependency, and it stays
byte-identical across the 4.0.0 bump above. The unshipped
experimental fixed-field 3.1.0 layout and its packet-added production decoder
are abandoned without authorizing deletion or regeneration of existing
experimental artifacts and without a reader compatibility promise. This
preservation constraint does not assert that a 3.1.0 fixture was produced;
Packet 10's [review remediation](spec_packets/_OLD/config-scope-resolution_10_remaining-automatic-values.md#review-remediation)
records the identified artifact inventory.
No WIT, CLI-output, or manifest schema version changes.

### Config Interner Contract (Normative — Packet 91)

- All production code reads a region's config via `region_map.config_for(&key)`
  rather than direct field access. The interner model is the only supported
  read path post-Packet 91.
- `configs` is non-empty by construction: every `RegionMapIR` is seeded with
  `ResolvedConfig::default()` at index 0, so `ConfigId::default()` (zero) is
  always a valid index. Legacy single-config flows produce a one-entry Vec
  and a single `ConfigId(0)`.
- `intern_config` uses linear-scan deduplication; equivalent configs reuse
  the same `ConfigId`. This prevents duplication in cross-product expansion
  (Packet 93) where many `(variant_chain)` entries share base config payload.
- `RegionMapIR.entries` cardinality is bounded by `DEFAULT_REGION_MAP_CAP`
  (currently `750_000`). Overflow surfaces `RegionMappingError::CapExceeded`
  naming the top-contributing `ObjectId`.
- `configs.first()` / `configs[0]` is **never a production config source**:
  because `ResolvedConfig`'s generated `PartialEq` compares every declared
  field, `extensions` included, and `run_slice` injects `slice_has_paint`
  into every painted job's config source, real configs intern at
  `ConfigId(1)` and above and `configs[0]` stays the untouched
  `ResolvedConfig::default()` placeholder (Packet 207).

Tested (property charter [`H-CONFIG-INTERN`](testing/properties.md#h-config-intern)): the
interner is compared case by case against an independent first-occurrence rank model over
canonical Postcard keys, seeded with the serialized default. Equal-but-independently-built
configs reuse an id, re-interning is idempotent, the pool grows exactly as the model predicts,
`config_for_raw` returns the interned input, and a real `RegionKey`/`RegionPlan` inserted with
the returned non-default id resolves through `config_for` to that config rather than to index
zero. The generator varies the declared field roster, so an interning difference in any
declared field is in scope of the property. `config_for` panics on broken construction invariants, so indexing an invalid id is not
treated as a missing-validator finding.

### `RegionMappingPlanProjection` (Internal Decoupling Type — Packet 87)

- **Scope:** internal to `slicer-core` and the runtime wrapper only. Not
  serialized, not transmitted at any IR or WIT boundary.
- **Purpose:** projection of the subset of `ExecutionPlan` (a scheduler-crate
  type) that `execute_region_mapping` reads — specifically
  `stage_invocations: &[(StageId, Vec<ModuleInvocation>)]`. Defined in
  `slicer-core/src/algos/region_mapping.rs`. Allows the kernel to remain
  IR-in/IR-out without importing scheduler types into `slicer-core`.

### Config Key Namespaces

Config keys follow a structured namespace convention used in `ResolvedConfig` and print-profile JSON:

- `object_config:<id>:<key>` — per-object override for the object whose `ObjectId` matches `<id>`. Recognised since DEV-040 (Packet 35a).
- `paint_config:<semantic>:<key>` — per-paint-semantic override. Applied during `PrePass::RegionMapping` when the region's polygons overlap a painted region for the corresponding `PaintSemantic`. Built-in `PaintSemantic` variants serialize as: `material`, `fuzzy_skin`, `support_enforcer`, `support_blocker`. `PaintSemantic::Custom(s)` serializes the inner string `s` verbatim (e.g. `paint_config:ironing:line_width`). Added in Packet 51.
- `tool_config:<tool_index>:<key>` — per-tool/extruder override keyed by the integer `tool_index`, resolved by `resolve_per_tool_configs`. A clean additive axis enabled by the region_id↔tool split (`PrintEntity.tool_index` is now a first-class selector). Consumed in **two** places, because a tool can be known at two different points:
  1. **Painted/material tools — at `RegionMapping`** (`region_mapping.rs`): the variant-chain cross-product splits a painted region into one `RegionPlan` per `("material", ToolIndex(n))` chain, and the `tool_config:<n>:<key>` overlay is applied to that chain at **highest precedence** (see below). This delivers per-tool **geometry** (`line_width`, etc.) for painted/MMU tools **without any pipeline reordering** — the tool is already known from the paint. (Verified end-to-end: `algo_region_mapping_tdd::region_mapping_applies_per_tool_config_overlay_to_painted_tool` → `classic_perimeters_tdd::per_region_line_width_sets_emitted_wall_width`.)
  2. **Every tool — at G-code emit** (`crates/slicer-gcode/src/emit.rs`, `retract_length_for_tool`): emit-time settings (e.g. the wipe-tower-owned `retract_length`) are overlaid by the entity's resolved `tool_index`, the one place *every* entity's tool is known.

  **Still out of scope:** per-tool *geometry* for **non-painted** tools (spatial / modifier-extruder / `DEFAULT_TOOL` fallback), whose tool is resolved *after* perimeter generation in `assemble_ordered_entities` (`crates/slicer-runtime/src/layer_executor.rs`); that would require moving tool resolution before the perimeter stages (a pipeline-ordering change). OrcaSlicer itself has no per-filament line-width — its per-tool *width* variation comes from the per-extruder `nozzle_diameter` vector (a base, selected by the region's extruder index) when width is a percentage; our explicit `tool_config:<n>:line_width` is a superset.

**Override precedence** (lowest → highest):

```text
global < object < layer range < modifier < paint semantic < tool
```

Per-tool config is applied **last (highest)**, mirroring OrcaSlicer's filament-override-last model (`PrintApply.cpp` applies the filament preset's overrides on top of print/object/modifier/material). At `RegionMapping` the per-tool overlay runs after the paint overlays for a painted tool's chain; at emit it overlays the global config.

When multiple paint semantics overlap a single region during `RegionMapping`, the host sorts the contributing semantics by the lexicographic order of `paint_semantic_namespace_key(&PaintSemantic)` ascending and overlays them in that order. The lexicographically-last semantic in sort order overlays last and therefore wins. This RegionMap-stage rule determines which semantic's config wins in `RegionPlan.config`. It is separate from chain identity: the `variant_chain` vector stays in the shared `(priority, semantic name)` order (IR 4; [`H-REGIONMAP`](testing/properties.md#h-regionmap)), and that order does not change this lexical overlay precedence or the tool overlay applied last. It is distinct from the `paint_order`-based rule, which governs intra-semantic polygon overlap during `PrePass::PaintSegmentation`: the highest `paint_order` wins, and equal-order conflicting values are a fatal error. The `paint_order` field is defined in `crates/slicer-sdk/src/prepass_builders.rs`; its resolution rule is documented in `04_host_scheduler.md` § "Layer::PaintRegionAnnotation Stage" and traced in `10_scenario_traces.md`.

**Overlap determination (Normative — Packet 51):** A region's polygons
are considered to overlap a `PaintSemantic` when
`slicer_core::intersection(region_polygons, semantic_region_polygons)`
returns ANY non-empty result (a single shared point or line segment
counts). The first such overlap found by the per-region traversal wins
the precedence vote for its semantic; all overlapping semantics
contribute their `ResolvedConfig` snapshot to `RegionPlan.paint_overrides`
for audit visibility.

#### Typed config-scope ingestion (TASK-564)

The three scope-carrying wire prefixes above are a **wire encoding**, not an
internal representation (ADR-0068). `ConfigIngestor`
(`crates/slicer-config/src/ingestion.rs`) is the single decoder: each flat
wire key `object_config:<id>:<key>`, `paint_config:<semantic>:<key>`, and
`tool_config:<u32>:<key>` is decoded at ingestion into a `ConfigScope`
variant (`Object` / `PaintSemantic` / `Tool` respectively) and its values
grouped into one `ScopeDelta` per scope. No module and no code outside
`ConfigIngestor` decodes these prefixes into scopes: modules receive typed
values, and the scheduler's compatibility resolvers consume the typed
`ScopedConfig` deltas `ConfigIngestor` produces (`ingest_scoped_config` in
`crates/slicer-scheduler/src/config_resolution.rs` routes its source map
back through this one decoder; that re-ingestion is transitional).

Values are typed against the assembled `ConfigSchemaRegistry` —
registry-directed ingestion is the single typing authority for authored
value shapes (bounds enforcement stays with the resolver's
`ConfigBoundsIndex`). `crates/slicer-model-io`'s 3MF adapter is deliberately
syntax-only: its JSON/sidecar conversions assign no declared type, so
string-authored sidecar values stay strings until ingestion types them.

A declared key whose authored shape the declaration cannot represent is
warned about (`IngestionWarning::UntypedValue`) and keeps its authored
value — loud, never silent. An undeclared key is likewise warned about and
kept, carrying a nearest-canonical-key suggestion
(`IngestionWarning::UnrecognizedKey`). This warn-and-keep contract is
tolerant mode (`ConfigIngestor::tolerant`), the mode every production entry
point constructs; the strict constructor `ConfigIngestor::new` instead
rejects such a shape with a fatal `ConfigIngestionError::TypeMismatch`. Two
classes remain fatal in **both** modes: malformed scope encodings
(`ConfigIngestionError::MalformedScopeKey`) and non-finite declared numeric
values.

The dynamic per-object height keys `object_height:<id>` remain wire inputs, not
an additional prefixed scope. The row-5 resolution module turns the applicable
inputs into `ResolvedObjectLayerConfig` for layer planning; no host namespace is
formatted across that WIT seam. Layer-range ingestion and the overlap behavior
described above remain explicitly queued for row 9.

---

## IR 6 — SliceIR

**Stage:** Output of `PrePass::Slice`, refined by `PrePass::ShellClassification`
and `PrePass::PaintSegmentation`, mutated before analysis by
`PrePass::SliceTransform` and after segmentation by
`PrePass::SlicePostProcess`

**Current schema_version: 4.12.0** (`CURRENT_SLICE_IR_SCHEMA_VERSION` in
`crates/slicer-ir/src/slice_ir.rs`). Recent minor bumps: 4.7.0 by P112 —
additive `ExtrusionJunction` / `ExtrusionLine` types for Arachne variable-width
walls; 4.8.0 — the typed `InternalBridgeInfill` extrusion role; 4.9.0 by packet
240a — the additive raft-substrate fields `GlobalLayer.is_raft` and
`SlicedRegion.raft_fill` (see "Raft substrate" below); 4.10.0 — the additive
per-polygon internal-bridge angle carrier
`SlicedRegion.internal_bridge_angles_deg` (see "Internal bridge support
gating" below); 4.11.0 by packet 60 — the additive un-compensated footprint
`SlicedRegion.uncompensated_polygons` (see below); 4.12.0 — the additive
full-width exposed slice-surface carriers
`SlicedRegion.top_surface_polygons` / `bottom_surface_polygons` (canonical
`stTop` / `stBottom` including the wall footprint, excluding upper/lower-layer
coverage; `#[serde(default)]`, so pre-4.12.0 documents decode with empty
vectors); 4.13.0 by packet
`orca-feature-gaps_45_object-level-shell-infill-planning` — the additive
infill-combination carriers `SlicedRegion.sparse_infill_height_mm`,
`SlicedRegion.combined_sparse_infill_areas` and
`SlicedRegion.sparse_infill_void_areas` (see below). The "Reservation Table —
perimeter parity roadmap (P102–P112)" at the end of this document is
authoritative for the reserved versions of *that roadmap only*; bumps after
4.7.0 fall outside it and are documented at their point of use. The doc comment
on `CURRENT_SLICE_IR_SCHEMA_VERSION` carries the full running history.

`SliceIR` and `SlicedRegion` are defined in
`crates/slicer-ir/src/slice_ir.rs`. A slice is identified by global layer index
and Z; each region carries object/region identity, polygons, infill areas,
optional non-planar surface, effective height, segment paint annotations, shell
depths, shell/bridge fill polygons, and its paint `variant_chain`. The removed
`external_contour` field is not part of the current schema.

Addressing (rust-audit-remediation_11_layer-and-parallel-vec-invariants): a
region is addressed by its full source origin `(object_id, region_id, ordered
variant_chain)` through `SliceIR::find_region` / `SliceIR::find_region_mut`
(the key is built by `SlicedRegion::source_key` and compared exactly and
order-sensitively by `SlicedRegion::matches_source_key`; an empty chain is a
real identity, never a wildcard) — never by a two-field `(object_id,
region_id)` key and never through a namespace decode (a minted modifier
sub-region id or paint-variant id matches only its own id, never its base). A
slice is addressed by its own `global_layer_index` through
`slicer_ir::layer_index::find_slice` / `find_slice_mut`, never by `Vec`
position.

`SlicedRegion.internal_solid_fill: Vec<ExPolygon>` is a `#[serde(default)]` dense-interior polygon carrier authored by shell classification. `SlicedRegion.internal_bridge_areas: Vec<ExPolygon>` is a `#[serde(default)]` qualification carrier authored by the host's internal-bridge gate and mirrored into module views; `SlicedRegion.internal_bridge_angles_deg: Vec<f32>` (`#[serde(default)]`, schema 4.10.0) is index-aligned with it. All three are additive, region-owned, and preserved through region partition/restore (the two internal-bridge carriers are split and restored polygon by polygon, never unioned, so the pairing survives).

`SlicedRegion.uncompensated_polygons: Option<Vec<ExPolygon>>` (`#[serde(default)]`, schema 4.11.0) is the canonical un-compensated reference footprint (`lslices_elfoot_uncompensated`). It is `Some` only on an elephant-foot-compensated layer and `None` everywhere else, so a 4.10.0 document decodes with `None`. Readers must use `SliceIR::object_reference_footprint` (`crates/slicer-ir/src/slice_ir.rs`), which unions each region's `uncompensated_polygons` when present and falls back to `polygons`; `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` and `PrePass::SupportAnalysis` are its three readers. `PrePass::PaintSegmentation` re-attaches the pre-split footprint after rebuilding variant regions, so support analysis running after paint still sees the reference geometry.

`SlicedRegion.top_surface_polygons: Vec<ExPolygon>` and `bottom_surface_polygons: Vec<ExPolygon>` (`#[serde(default)]`, schema 4.12.0) are the full-width exposed `stTop` / `stBottom` slice surfaces (wall footprint included) authored by `PrePass::ShellClassification` before `Layer::Perimeters` wall-inset fill partitioning; `bottom_surface_polygons` excludes bottom bridge areas. Unlike `top_solid_fill` / `bottom_solid_fill`, they are not clipped to the wall inset, so consumers such as `top-surface-ironing` can recover the canonical `Layer::make_ironing` ironing footprint (`intersection_ex(polys, offset(lslices, -inset))`). They are empty on covered layers and preserved through `PrePass::PaintSegmentation`, `PrePass::SlicePostProcess`, and modifier-region splits.

`SlicedRegion.sparse_infill_height_mm: Option<f32>`, `SlicedRegion.combined_sparse_infill_areas: Vec<ExPolygon>` and `SlicedRegion.sparse_infill_void_areas: Vec<ExPolygon>` (`#[serde(default)]`, schema 4.13.0) are the additive `PrintObject::combine_infill` carriers produced by `PrePass::ShellClassification` when `infill_combination` is enabled. On the uppermost layer of a combined sparse group, `sparse_infill_height_mm` is `Some(sum of grouped layer heights)` and `combined_sparse_infill_areas` holds the thick intersection emitted at that summed height; on grouped lower layers the cleared zone is recorded in `sparse_infill_void_areas` and excluded from sparse emission. `sync_perimeter_infill_areas_into_slice` clips both polygon carriers to the partitioned sparse bucket so they stay inside the effective wall inset `W` and disjoint from bridge/bottom/top/internal-solid buckets. All three fields decode as `None` / empty from pre-4.13.0 documents (uncombined), and the sparse holders (`rectilinear-infill`, `gyroid-infill`, `lightning-infill`) scale combined sparse flow by `sparse_infill_height_mm / effective_layer_height` while leaving uncombined remainders and wall roles at the original per-layer height. The additive `slice-region-view` accessors are `sparse-infill-height-mm`, `combined-sparse-infill-areas` and `sparse-infill-void-areas`; `wave-overhangs` does not read them and keeps its bridge-flow scaling unchanged.

### Stage commit and output carriers (packet 60)

The Tier-2 `LayerStageCommit::SlicePostProcess` variant is **removed** with the
retired `Layer::SlicePostProcess` stage; no world-layer commit mutates
`SliceIR`. Whole-print slice mutation uses the single
`PrepassStageOutput::SlicePostProcess` carrier (`slicer_core::stage_io`), emitted
by both `PrePass::SliceTransform` and `PrePass::SlicePostProcess`; the runtime's
`commit_stage_output` selects the commit semantics from the stage id and applies
`apply_slice_mutator_output` (`crates/slicer-runtime/src/slice_postprocess_commit.rs`).
An unknown `RegionKey` rejects the whole commit before any mutation, leaving the
blackboard unchanged.

### Post-`Layer::Perimeters` invariant: five canonical fill polygons

The `internal_solid_fill` bucket (converted sparse islands and deep shell
bands) is emitted as `InternalSolidInfill` by the module holding
`claim:internal-solid-fill`, selected by `internal_solid_fill_holder`.

After the host runs `sync_perimeter_infill_areas_into_slice` at
`Layer::Perimeters` commit (see
`crates/slicer-runtime/src/region_partition.rs`), the contract is conditional on
`W = PerimeterIR.regions[i].infill_areas ∩ SlicedRegion.polygons` — the
effective wall inset, not the donor's whole object geometry:

1. **Nonempty `W`:** `bridge_areas`, `bottom_solid_fill`, `top_solid_fill`,
   `internal_solid_fill`, and `sparse_infill_area` are pairwise disjoint subsets
   of `W`, and their union is `W`, under the strict precedence
   `bridge > bottom > top > internal > sparse` (OrcaSlicer
   `PrintObject::prepare_infill` parity; the internal bucket carries the
   converted sparse islands of `minimum_sparse_infill_area` — the PrePass
   shell-band marker content carves to empty here because it is a subset of
   `top_solid_fill`). An unsupported span is classified in
   `PrePass::ShellClassification` against the raw previous cross-section
   (canonical `detect_surfaces_type` (`PrintObject.cpp`)), after `PrePass::SliceTransform` has
   applied pre-analysis mutations; the stage does not subtract a second lower layer.
2. **Empty `W` with nonempty `PerimeterRegion.walls`:** the walls consumed the
   cross-section: an empty wall inset yields no canonical bridge or top surface,
   and all five canonical fill roles are empty. Canonical
   `LayerRegion::slices_to_fill_surfaces_clipped` builds each typed surface as
   slice ∩ the perimeters' fill area, so an empty fill area produces no
   bridge/top surface there.
3. **Empty `W` with no walls:** the original `bridge_areas` is preserved,
   `top_solid_fill` becomes the original top minus bridge, and
   `bottom_solid_fill` / `internal_solid_fill` / `sparse_infill_area` are empty.
   This branch makes NO subset claim against the empty `W` — it is not the case
   that "all roles are subsets".
4. **Missing donor** for an ordinary, virtual or modifier region is NOT fatal:
   the roles stay at their `PrePass` values (minus the shell-band marker carve
   from `internal_solid_fill`) and a `log::warn!` names the object and source
   region; a modifier child's warning also names the parent region. The
   stage-ordering fatals are a missing staged `SliceIR` or `PerimeterIR`
   (`LayerStageError::FatalModule`, stage `Layer::Perimeters`, module
   `host:region_partition`); the missing-perimeter path re-stages the taken
   slice. A rejected modifier split is also fatal, but it restores the
   entry-state slice first (see item 6).
5. Donor joins are exact on `(object_id, source region_id, ordered
   variant_chain)`; modifier children decode only their parent region id for the
   donor lookup while preserving their own object and ordered chain.
6. The hook is arena-local and transactional at its own boundary: role sync and
   the modifier split run on a working copy, and a rejected modifier split
   (full-identity collision or an unencodable parent id) re-stages the
   ENTRY-STATE slice, so `arena.slice()` is never left `None` or
   half-repartitioned. It makes no claim about earlier module commits. The
   immutable Blackboard `Arc<Vec<SliceIR>>` is unchanged.

These branches are property-tested under the `H-RUNTIME-PARTITION` charter
(`docs/testing/properties.md#h-runtime-partition`); recorded measurements and
provenance are in `docs/testing/proptest-runtime-evidence.md`.

Each fill claim holder (`claim:sparse-fill`, `claim:top-fill`,
`claim:bottom-fill`, `claim:bridge-fill`; see `docs/03_wit_and_manifest.md`)
emits over exactly one of these polygons with zero polygon math; the
internal-solid bucket is emitted by its `claim:top-fill` holder as
`ExtrusionRole::InternalSolidInfill`. Exception:
order-locked paths (ADR-0063) are self-clipping and may extend into
neighboring fill domains; the linker differences untagged fill of the same
region by their swept footprint instead of clipping them.

Internal-bridge candidates difference sparse-infill input by already-claimed
`bridge_areas` before generating internal bridge polygons.

#### Internal bridge support gating (single producer)

`PrePass::ShellClassification`'s internal-bridge gate
(`gate_internal_bridge_sites` in
`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) is the only
internal-bridge producer. It qualifies `internal_solid_fill` surfaces against
the deep sparse infill below, writes the qualified polygons into
`internal_bridge_areas`, appends them to `bridge_areas` (so the
Perimeters-commit partition cuts them out of sparse infill), and writes one
bridge line direction per polygon into `internal_bridge_angles_deg`:

- Candidates are presorted as canonical does (bbox min x, then min y; with
  more than two, the tail by distance from the first candidate's bbox max).
- Each angle comes from
  `slicer_core::algos::bridge_over_infill::internal_bridge_angles`: canonical
  `determine_bridging_angle` over the outline of
  `expand(candidate, spacing) ∩ deep_infill_area`, anchored on the boundary
  polylines of `expand(fill area, 1.3 × spacing)` and
  `expand(limiting area, 0.3 × spacing)`. Those are canonical's fallback
  anchors; the real lower-layer sparse lines do not exist yet at prepass time
  (see `docs/DEVIATION_LOG.md`). A positive `internal_bridge_angle` overrides
  the angle, and a candidate whose area-class bridging region
  (`expand(candidate, spacing) ∩ deep_infill_area`) grown by `3 × spacing`
  meets an earlier candidate's region reuses that one's angle. Both collision
  operands are the area-class region, matching canonical's detection radius
  (canonical grows the constructed `bridging_area`; this host pass does not
  construct the anchor-grown area — canonical growth beyond the candidate is
  DEV-150).
- Angles are in degrees of line direction, the same convention as
  `bridge_orientation_deg`. An empty vector means "use
  `bridge_orientation_deg`" for every polygon (pre-4.10.0 fixtures).

When `enable_extra_bridge_layer` is enabled, canonical
`PrintObject::bridge_over_infill`'s extra-layer phase runs against each
qualified layer and the layer directly above it. The source layer's bridge
polygons are first shrink-expanded by the solid-infill extrusion **width**
(removing trivial slivers), then intersected with the upper layer's
`stInternal ∪ stInternalSolid` surfaces — this IR's sparse claim
(`infill_areas − top ∪ bottom ∪ external bridge`) plus
`internal_solid_fill`. The overlap is shrink-expanded again, and the result is
appended to the upper layer's `internal_bridge_areas` and `bridge_areas` at the
canonical second-bridge angle: the source layer's last internal-bridge angle
plus 90°. The converted area leaves the upper layer's dense-interior and
top-solid claims, matching canonical's surface replacement (canonical emits
`stSecondInternalBridge` and its own interim workaround reclassifies it to
`stInternalBridge`; the non-overlapping leftover keeps its original type).

The fill module holding `claim:bridge-fill` emits `bridge_areas −
internal_bridge_areas` at `bridge_orientation_deg`, and each internal polygon
`i` (clipped to the partitioned `bridge_areas`) as `InternalBridgeInfill` at
`internal_bridge_angles_deg[i]`. `Layer::InfillPostProcess` constructs no
internal-bridge paths.

### Raft substrate (packet 240a — additive, schema 4.9.0)

`SlicedRegion.raft_fill: Vec<ExPolygon>` (`#[serde(default)]`) is an additive
transient per-region raft carrier. The raft-default producer populates it on
raft-marked layers; runtime commit stores it in `SlicedRegion`, and the emitter
converts it to ordinary ordered `RaftInfill` entities at raft-band layers while
preserving open hatch contours. Packet 240a landed the field, the `raft-fill` accessors on both
`slice-region-view` and `perimeter-region-view` (`docs/03_wit_and_manifest.md`),
and a `split_field!` entry in `crates/slicer-runtime/src/region_partition.rs`.

`GlobalLayer.is_raft: bool` (`#[serde(default)]`) marks membership of the
**positive raft offset band**. `GlobalLayer` is the `LayerPlanIR` global-layer
record, defined alongside `SliceIR` in `crates/slicer-ir/src/slice_ir.rs`.

- Raft layers occupy the contiguous global index prefix `0..N-1`, where
  `N = support_raft_layers`; model layers shift up to `N..`.
- The first printed **model** layer is therefore global index
  `support_raft_layers`. The first **physical** layer is always global index
  `0` — under this band the raft *is* the physical first layer.
- Layer indices remain `u32`. No field changed type, and raft-ness must never
  be inferred from the index — read `is_raft`.
- `GlobalLayer.index` still equals that layer's position in
  `LayerPlanIR.global_layers`. The positional-consumer contract is **upheld**,
  not repaired; the remedy — gating the single-wall clamp on
  `layer_index == support_raft_layers` in `run_perimeters`
  (`modules/core-modules/classic-perimeters/src/lib.rs`) and its arachne twin —
  continues to hold unchanged under the band.

`com.core.layer-planner-default` emits the band, reading `support_raft_layers`
from its declared config schema (`type = "int"`, default `0`). Raft-default
populates `raft_fill` before model-layer output; raft entities emit before model
layers, and model-layer scheduling is shifted above the raft band where
applicable. No-raft behavior remains unchanged. Raft-band Z values are computed
in `f64` from `support_raft_layers`, `initial_layer_print_height`, and `layer_height`,
with exactly one terminal cast to `f32`, preserving parity with
`generate_object_layers`.

Object-bottom predicates resolve `support_raft_layers`, while physical-first-layer
flags remain layer 0; `SupportContactParams` receives the raft boundary through
`resolve_contact_params`. The three converted sites are the sharp-tail gate and
enforce window in `detect_support_contacts`, and overlap-key selection in
`run_perimeters`. Physical/local-index guards remain unchanged: first-layer flow
and `is_initial_layer`, the no-predecessor `layer_height_mm` guard, and local
`layer_id == 0`/`idx == 0` guards.

The post-240b producer/rendering state is authoritative. Support-branch/raft-plane
interleave on non-band routing is an accepted, human-waived residual deviation;
see the companion row in `docs/DEVIATION_LOG.md`.

### Modifier sub-regions

A *modifier sub-region* is a wall-less region spawned by a modifier volume. A
modifier volume (e.g. a density / speed override) does **not** carve its own
walls. Packet 132 (`132_modifier-region-split`, binding per ADR-0030 —
*Modifier splits fill, not perimeters*) instead spawns **wall-less sub-regions**
that share the base region's walls: a sub-region carries
`wall_source_region_id = Some(base)` so the perimeter stage traces walls once on
the base region and the sub-region's infill is emitted against that shared wall
geometry (no duplicate outer wall). ADR-0030 is the governing decision; the
binding implementation and tests live in packet 132.

**Per-sub-region config binding.** Each sub-region is bound to its own resolved
config via the `stamp_modifier_sub_region_configs` map keyed by `region_id`
(see `stamp_modifier_sub_region_configs` in
`crates/slicer-core/src/algos/region_mapping.rs`: it overlays the
modifier volumes' config deltas onto the base `ResolvedConfig`, skipping
`support_enforcer` / `support_blocker` subtypes, and returns a
`BTreeMap<region_id, ResolvedConfig>` stamped per sub-region). For a painted
parent, the modifier delta is overlaid onto that painted chain's resolved
config; the base and every painted parent remain pure outside their own
modifier child.

**Sub-region `region_id` namespace.** Sub-region IDs carry a dedicated high-bit
namespace marker over a payload derived from the base region ID. This keeps the
namespace disjoint from both ordinary/base IDs and paint's `1_000_000`-stride
namespace:

```
sub_region_id = MODIFIER_VARIANT_REGION_ID_FLAG |
                (base_region_id * MODIFIER_VARIANT_REGION_ID_STRIDE + hash)
```

where `MODIFIER_VARIANT_REGION_ID_STRIDE = 1_000_003` (the next prime above
paint's `1_000_000`, hence coprime) and
`MODIFIER_VARIANT_REGION_ID_FLAG = 1 << 63`. The shared
`slicer_ir::region_id::modifier_sub_region_id` helper — with
`modifier_sub_region_id_fits`, `is_modifier_namespace_id`, and
`slicer_ir::region_id::modifier_base_region_id` beside it, all in
`crates/slicer-ir/src/region_id.rs` — folds a stable hash of the object ID
and the modifier footprint's sliced contour points into a non-zero value below
the stride. Both the RegionMap kernel and the Tier-2 partition use that helper,
so the same layer cross-section produces the same ID; the hash never depends on
HashMap iteration. `MODIFIER_FOOTPRINT_REGION_ID = u64::MAX` remains reserved
for raw host staging and is not a sub-region ID. A child rooted in an
unpainted parent carries an empty `variant_chain`; a child rooted in a painted
parent retains that parent's `variant_chain` and uses the painted parent ID in
the namespace payload. This keeps the full `RegionKey` identity while the base
and painted parents remain pure outside their own child. The
`slicer_ir::region_id::modifier_base_region_id` helper masks the namespace bit
before inverting the payload to the parent ID. The infill linker reads only
`wall_source_region_id` + `tool_index` + the four fill polygons (packet
132/133). Modifier meshes are sliced per layer before partition-time splitting.
For overlapping non-support modifier volumes, priority is applied first and
document order breaks ties: the first winning modifier owns the footprint, and
subsequent modifiers intersect only the remaining base area.

**Full-identity collision rejection.** The modifier splitter rejects a collision
on the full identity `(object_id, minted modifier region_id, ordered
variant_chain)`; an equal numeric id on a different object or chain is a
different identity and is not rejected. The splitter works on a copy and assigns
only on success, so a rejection leaves the input `SliceIR` unchanged; the
`Layer::Perimeters` hook adds the arena-level rollback described above.

**Child fill carriers.** Modifier children add no `PerimeterIR` walls and keep
per-polygon `internal_bridge_areas` / `internal_bridge_angles_deg`
index-aligned; an empty angle Vec falls back to `bridge_orientation_deg` (never
union the carriers into one angle-ambiguous polygon).

This behavior is property-tested under the `H-RUNTIME-MODIFIERS` charter
(`docs/testing/properties.md#h-runtime-modifiers`); recorded measurements and
provenance are in `docs/testing/proptest-runtime-evidence.md`.

`ExPolygon`, `Polygon`, and `Point2` are shared geometry types defined in
`crates/slicer-ir/src/slice_ir.rs`; polygon contours are counter-clockwise,
holes are clockwise, and `Point2` uses native 100 nm integer units.

---

## IR 7 — PerimeterIR

**Stage:** Output of `Layer::Perimeters`, mutated by `Layer::PerimetersPostProcess`
**Current schema_version: 1.2.0** (Bumped additively from 1.1.0 to 1.2.0 by packet `orca-feature-gaps_09_fuzzy-skin-gate-and-mode-keys` for the additive `LoopType::Hole` variant carrying canonical contour-vs-hole identity on `WallLoop`; previously bumped additively from 1.0.0 to 1.1.0 by packet 193 for the optional `Point3WithWidth.overhang_distance_mm` field.)

`PerimeterIR`, `PerimeterRegion`, `WallLoop`, `WallFeatureFlags`,
`WallBoundaryType`, `MaterialBoundarySegment`, `LoopType`, and `WidthProfile`
are defined in `crates/slicer-ir/src/slice_ir.rs`. A perimeter region contains
walls, remaining infill areas, seam candidates, and an origin-scoped optional
resolved seam. Wall feature flags are parallel to path points; material-boundary
segments record half-open contour ranges and the tools on each side.
`LoopType::Hole` marks a closed wall boundary enclosing open space; both
perimeter generators populate it (classic from the ring's hole role, Arachne
from closed counter-clockwise input winding), and `fuzzy-skin` reads it as
`is_contour == false` for canonical `should_fuzzify`.

#### Variable-width geometry (Packet 103 — additive, schema 4.3.0)

`ThickPolyline` and `Point2WithWidth` are the 2-D input types consumed by Arachne
perimeter generation before conversion to `ExtrusionPath3D`.

`Point2WithWidth` and `ThickPolyline` are defined in
`crates/slicer-ir/src/slice_ir.rs` as the variable-width 2D Arachne input
types. `variable_width` converts them to an `ExtrusionPath3D` with the stated
default factors.

`variable_width(thick: &ThickPolyline, role: ExtrusionRole) -> ExtrusionPath3D`
maps each `Point2WithWidth` to a `Point3WithWidth` with `z = 0.0`,
`flow_factor = 1.0`, `overhang_quartile = None`, `dist_to_top_mm = 0.0`,
`speed_factor = 1.0`, and the
supplied `role` passed through unchanged.

`ExtrusionPath3D` and `Point3WithWidth` are defined in
`crates/slicer-ir/src/slice_ir.rs`. Paths carry points, role, a uniform
speed factor, and an optional authored tool index. Point records carry position,
width, flow, support distance, optional overhang quartile, and optional signed
distance to the previous-layer boundary; `None` means no boundary measurement.

##### `ExtrusionPath3D.tool_index` — authored coloring carrier (packet 226; ADR-0058)

`ExtrusionPath3D` carries a fourth field, `tool_index: Option<u32>`, declared
`#[serde(default)]` and positioned after `speed_factor`. It mirrors the
`tool-index: option<u32>` member of the `extrusion-path3d` WIT record in
`crates/slicer-schema/wit/deps/types.wit` (the `slicer:types` package (`geometry` interface) is
deliberately left unversioned per ADR-0044 — no version tax).

Semantics:

- `None` — **the host resolves the tool per region** via
  `resolve_region_tool_index` (material paint in the variant chain, else a
  modifier `extruder` delta, else `0`). This is the pre-existing behaviour and is
  unchanged. Perimeter, support, and finalization stages all emit `None`.
- `Some(t)` — **module-authored coloring**, honored only when the two-sided
  authored-coloring grant holds AND `t < tool-count` (the host-services function
  reporting the number of configured tools, minimum 1). When honored, `Some(t)`
  **overrides** the region-resolved tool, including a material-variant tool.

The grant is two-sided (ADR-0058): the module's manifest must disclose
`claim:authored-coloring`, **and** the fill-role claim it holds for that region
must be listed in the region's `fill_authored_coloring` config key
(`Vec<String>` on `ResolvedConfig`). Either side missing denies the grant, and
the default is deny — `fill_authored_coloring` defaults to empty, so no module
authors a tool until an operator opts its fill role in. Ungranted, or
`t >= tool-count`, the host **strips** the value to `None` at the marshal/commit
boundary (`convert_infill_output`) and resolves the tool per region exactly as
for `None` — silent and deterministic, never an error, so modules never have to
guard. The gate exists because a tool change is not free: it costs a physical
toolchange and wipe-tower purge volume, so a module that should not be choosing
tooling must not be able to. Consequently the
infill linker treats per-path `tool_index` as a chaining-compatibility axis:
paths whose `tool_index` differs are never chained together.

#### Arachne extrusion-line geometry (Packet 112 — additive, schema 4.7.0)

`ExtrusionLine` and `ExtrusionJunction` are the variable-width polyline types
produced by the real Arachne beading-strategy pipeline (packets 110–112:
Voronoi → `SkeletalTrapezoidation` → centrality → per-edge bead-count →
propagation → `generate_toolpaths` → stitch → simplify → remove-small),
mirroring OrcaSlicer's Arachne `ExtrusionLine`/`ExtrusionJunction`
(`libslic3r/PerimeterGenerator.hpp`). They sit upstream of the existing
`ExtrusionPath3D`/`Point3WithWidth` pair above — `ExtrusionLine` is the
Arachne-native shape (ordered junctions + per-line topology flags);
`extrusion_line_to_extrusion_path3d(line, role) -> ExtrusionPath3D` converts
one into the other for assignment to `WallLoop.path`, the same way
`variable_width()` converts a `ThickPolyline`.

`ExtrusionJunction` and `ExtrusionLine` are defined in
`crates/slicer-ir/src/slice_ir.rs`. A line contains ordered junctions, inset
index, and `is_odd`/`is_closed` topology flags. The new fields use serde
defaults for compatibility with older serialized SliceIR values.

Both new fields (`perimeter_index`, `is_odd`, `is_closed`) carry
`#[serde(default)]`, making the addition backward-compatible: a pre-bump
JSON fixture with neither field present still deserializes (`is_odd` and
`is_closed` default to `false`), which is what the schema-version table
below classifies as an **additive** (minor) bump rather than a breaking one.
`CURRENT_SLICE_IR_SCHEMA_VERSION` moves **4.6.0 → 4.7.0** for this addition
— see the Reservation Table entry below.

**WIT boundary.** `ExtrusionLine`/`ExtrusionJunction` mirror onto WIT
`extrusion-line`/`extrusion-junction` records in
`crates/slicer-schema/wit/deps/ir-types.wit`. Unlike most IR additions,
these do NOT round-trip through a `SliceRegionView` accessor read by an
arbitrary guest module — the only production consumer is the new
`host-services::generate-arachne-walls` WIT function
(`crates/slicer-schema/wit/deps/common.wit`), which returns
`result<list<extrusion-line>, string>` from a host-side call to
`slicer_core::arachne::pipeline::run_arachne_pipeline`. `arachne-perimeters`
(the WASM guest) calls this host service because it cannot link the
  `host-algos`-gated Voronoi/SkeletalTrapezoidation/beading code itself
  (`rayon` + `boostvoronoi` are native-only) — see the host-service bridge
  record in `docs/DEVIATION_LOG.md` for the full architecture rationale.

#### Arachne printable lines versus inner-contour markers (packet proptest-openrscad_10)

This subsection clarifies the existing semantics. It changes no field, schema version or WIT
record.

- **Two kinds of line.** `run_arachne_pipeline` returns `(printable_lines, inner_contour)`. A
  printable line has a **nonzero first-junction width**. `separate_out_inner_contour`
  (`crates/slicer-core/src/arachne/separate_inner_contour.rs`) looks only at the **first**
  junction: a line whose first width is zero is an inner-contour marker, not an extrudable wall.
- **Later junctions may be zero-width.** A printable line can still have zero-width junctions
  after its first one. These are the limited strategy's legitimate interior sentinels, so "every
  printable width is positive" is not part of the contract.
- **Per-point arrays.** On a `WallLoop`, `path.points`, `width_profile.widths` and
  `feature_flags` are parallel **by point**, not just equal in length. Entry `i` of each belongs to
  the same point, so a winding reversal must reverse all three together.
- **Closure.** `ExtrusionLine::is_closed` is asserted to mean "the endpoint XY repeats" only where
  the stitcher produced an explicit repeated endpoint. Canonical `WallToolPaths::stitchToolPaths`
  can set the closure flag without appending that repeat, and legitimately open paths (thin walls,
  stitched odd chains) exist. Nothing may fabricate closure for an open line.

The property charters
[`H-ARACHNE-PIPELINE`](testing/properties.md#h-arachne-pipeline) (output roles, markers, closure)
and [`M-ARACHNE-BUILD`](testing/properties.md#m-arachne-build) (per-point alignment through
`build_walls`) test these rules.

#### Classic-wall closure and fuzzy-skin span semantics (packet proptest-openrscad_12)

This subsection clarifies existing IR semantics. It changes no field, schema version or WIT
record.

- **Classic ordinary walls.** On the tested native no-medial-axis path, an ordinary
  `Outer`/`Inner` wall carries one point per offset-ring vertex plus an explicit closing repeat.
  `path.points`, `width_profile.widths` and `feature_flags` are parallel by point, the closing
  width/flag mirror the first entry, and the `perimeter_index` is the band that produced the wall.
  The requested wall count is an upper bound, not a promised emitted count; tiny or degenerate
  shapes may emit fewer bands or nothing.
- **Fuzzy-skin spans.** `apply_fuzzy_skin` consumes every input point, flag and profile width
  once in order. An unselected segment, or a selected zero-length segment, copies its endpoint
  exactly and inserts nothing. A selected nonzero segment inserts at least one synthetic sample.
  Inserted sample metadata is synthetic: the inserted sample's flag comes from the segment
  start, its width and profile width from the segment end (canonical `fuzzy_extrusion_line`,
  `FuzzySkinMode::Displacement`), its `flow_factor` interpolates, and overhang annotations
  reset. The retained contract is exact
  preservation of unselected spans and original endpoints plus a measured displacement envelope
  for inserted samples, not universal metadata preservation.

The property charters
[`M-CLASSIC-WALL-STRUCTURE`](testing/properties.md#m-classic-wall-structure),
[`M-CLASSIC-BAND-SELECTION`](testing/properties.md#m-classic-band-selection),
[`M-FUZZY-SPAN-PRESERVATION`](testing/properties.md#m-fuzzy-span-preservation) and
[`M-FUZZY-DISPLACEMENT`](testing/properties.md#m-fuzzy-displacement) test these rules.

#### Overhang quartile bucketization (Normative — Packet 57)

The four overhang speed bands map to signed-distance thresholds from
the previous-layer support polygons (negative = unsupported):

| Quartile | Signed distance `d` (multiples of width `w`) | Speed key            |
|----------|----------------------------------------------|----------------------|
| 1 (least supported) | `d < -0.5 w`                       | `overhang_1_4_speed` |
| 2                   | `-0.5 w ≤ d < -0.25 w`             | `overhang_2_4_speed` |
| 3                   | `-0.25 w ≤ d < 0`                  | `overhang_3_4_speed` |
| 4 (fully supported) | `d ≥ 0`                            | `overhang_4_4_speed` |

`w` is the per-point extrusion width from `Point3WithWidth.width`.
OrcaSlicer uses `<` for interval boundaries; this implementation
mirrors that exactly.

Invariants:

- `overhang_quartile` is populated ONLY for roles in
  `{OuterWall, InnerWall, ThinWall, OverhangPerimeter}`. All other roles remain `None`
  even when overhanging — bridge-family, infill, supports, and ironing
  use their own role base speeds; overhang modulation applies to walls
  only.
- Layer 0 (no previous layer to classify against) leaves all
  `overhang_quartile` values `None` regardless of config.
- An all-zero `overhang_*_4_speed` config (all four keys 0) short-circuits
  the classifier (no work performed, output byte-identical to pre-packet
  legacy path).

`SeamCandidate`, `SeamReason`, and `SeamPosition` are defined in
`crates/slicer-ir/src/slice_ir.rs`; the resolved seam position is diagnostic,
while seam-first geometry is represented by the first point of the wall path.

---

## IR 8 — InfillIR

**Stage:** Output of `Layer::Infill`, mutated by `Layer::InfillPostProcess`

**Current schema_version: 1.3.0** (authoritative source: `CURRENT_INFILL_IR_SCHEMA_VERSION` in `crates/slicer-ir/src/slice_ir.rs`). 1.3.0 (packet `orca-feature-gaps_64_narrow-internal-solid-concentric`) adds the additive `#[serde(default)]` `InfillRegion.narrow_internal_solid_fill: Vec<ExPolygon>` bucket: the internal-solid holder's canonical `split_solid_surface` narrow part, the exact area it fills with `FillConcentricInternal`. `infill-gap-fill` excludes it from gap fill, and every `Layer::InfillPostProcess` module re-emits it verbatim under ADR-0028's full re-emit contract. 1.1.0 adds the additive `InfillRegion.variant_chain: Vec<(String, PaintValue)>` carrier (seam identity): the full paint variant chain of the source region, so the infill linker and post-process consumers re-attribute output to the painted variant rather than the chain-less base. The field is `#[serde(default)]`, so pre-1.1.0 fixtures parse to an empty chain (unchanged behaviour for unpainted regions). 1.2.0 (packet `layer-module-preparation_01`) adds the additive `#[serde(default)]` ordered `InfillRaftRegion.variant_chain` carrier, so every committed raft-fill group in `InfillIR.raft_regions` (the separate non-path raft substrate from packet 240b) keeps full source identity `(object_id, region_id, ordered variant_chain)` — raft commits key per full source origin, never per map-space address; an empty chain is the exact identity of a genuinely chain-less source, never a wildcard, and the chain serializes explicitly (no `skip_serializing_if`). Prior versions: 1.2.0 → 1.1.0 → 1.0.0.

`InfillIR` and `InfillRegion` are defined in
`crates/slicer-ir/src/slice_ir.rs`. Each layer carries region-scoped sparse,
solid, and ironing extrusion paths.

**Empty-commit protocol (ADR-0028 §Amendment 2026-09-29).** `Layer::Infill` is a
merge stage: an invocation that emits no paths commits nothing (`Ok(None)`), and
the prior `InfillIR` is preserved. `Layer::InfillPostProcess` is
replace-with-complete-re-emit: an invocation that *ran* and re-emitted no paths
commits the **empty replacement set** (no regions, no raft regions), because
zero paths there is a clip verdict, not an absence. Only genuinely absent
invocations — zero registered modules, a region-split skip, a missing component
— leave the prior `InfillIR` in place. Conflating the two resurrected the raw,
unclipped emitter envelope the infill linker had just rejected (wayfinder
perf-vs-orca tickets 35/37).

Infill is the only producer that may set `ExtrusionPath3D.tool_index` to
`Some(t)` (authored coloring, packet 226 / ADR-0058); see the
`ExtrusionPath3D.tool_index` subsection under IR 7 for the field semantics. An
out-of-range value is ignored and the host resolves the tool per region, and
`None` is the serde default, so `InfillIR` consumers that ignore the field see
exactly the pre-226 behaviour.

---

## IR 9 — SupportIR

**Stage:** Output of `Layer::Support`, mutated by `Layer::SupportPostProcess`

**Current schema_version: 2.1.0** (`CURRENT_SUPPORT_IR_SCHEMA_VERSION` in
`crates/slicer-ir/src/slice_ir.rs`). 2.1.0 (packet `layer-module-preparation_01`)
adds the additive `#[serde(default)]` ordered `SupportEntry.variant_chain`
carrier — a printed support row keeps the full source origin
`(object_id, region_id, ordered variant_chain)` it was derived from; the chain
serializes explicitly (`[]` round-trips; an empty chain is the exact identity of
a genuinely chain-less source, never a wildcard). Major bump 2.0.0 by packet
220 — the flat per-region path lists were replaced by attributed
per-body/role entries (breaking). Prior versions: 2.0.0 → 1.0.0.

`SupportIR` and `SupportEntry` are defined in
`crates/slicer-ir/src/slice_ir.rs`. Each layer carries a
`entries: Vec<SupportEntry>` collection. Each `SupportEntry` carries
`family_id`, `body_id`, the source `demand_ids`, `object_id`, `region_id`, the
ordered source `variant_chain`, a `role: SupportRole`, and the printable
`paths: Vec<ExtrusionPath3D>` for that body/role. Attribution is per
ordered entity: body and demand identities remain opaque token IDs and every
attribution (family/body/demand → source) keeps the entry's exact ordered
chain rather than collapsing to a map-space address (ADR-0073).

`SupportRole` is `{ SupportBody, TopInterface, BaseInterface, BottomInterface, Raft,
Ironing }`. One entry is emitted per body/role — a single body may produce
several entries (one per role), and each entry's paths are the renderer's
printable extrusion output for that attributed body/role. The old flat
per-region path lists (one `SupportRegion` per region carrying all four
path lists) are gone; attribution is now carried on each entry.

Packet 172 routing: support-body and raft paths are emitted on the support
tool; interface paths and ironing paths are emitted on the interface tool.
Selection is region-scoped through `object_id` and `region_id`.

Mixed-family attribution: each demand is tracked by a `support_demand_id`,
and family attribution is decided at the host support-plan merge point rather
than by geometry. An entry is retained only when
`SupportAnalysisIR::family_assignments` contains the row addressing the
entry's full source origin — the chain-bearing `SupportSourceKey`
(`object_id, region_id, ordered variant_chain`; deliberately no layer
coordinate, per ADR-0073) — that equals the entry's `family_id` and the
producing module's manifest claims include the matching
`support-family:<family_id>` claim. The check is per entry and default-deny: a
trespassing entry is dropped with a diagnostic (warn code `1206`) instead of
being arbitrated against a competing family, so per-demand family attribution
is preserved end-to-end and is independent of plan arrival order. The
ownership row addresses the entry's exact ordered chain — a chain-ignored
pair-key assignment lookup is never substituted here.

Packet 205c introduced origin-preserving per-region support output; packet 220
subsequently superseded its `SupportIR` shape with attributed `SupportEntry`
entries. The entries shape is authoritative.

Same-family aggregation may union compatible bodies, but the resulting
entry/body retains every contributing source demand ID exactly once;
cross-family ownership is never resolved by arrival order.

Support aggregation keys on declared identity, applies default-deny family
ownership, enforces `MAX_BODY_EXTENT_UNITS`, and applies the documented
own/foreign territory trim rule.

---

## IR 9a — SupportGeometryIR

**Stage:** Output of `PrePass::SupportGeometry` — coarse outline prepass results,
committed before `SupportPlanIR` within the same stage.

**Current schema_version: 2.0.0** (authoritative source:
`CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION` in `crates/slicer-ir/src/slice_ir.rs`).
Major bump by packet `layer-module-preparation_01`: the `entries` map key
`SupportGeometryKey` gains the ordered `variant_chain` identity component
("Field type changed | Major (1.x → 2.0)" in the IR Versioning Contract — the
widening changes owner identity/encoding even though the map's field spelling
is unchanged). The widened key retains every former component — layered
`global_support_layer_index`, `object_id`, `region_id` — plus the exact ordered
chain; the `u32::MAX` intermediate-sentinel semantics are preserved.

**Producer:** The host built-in commits `SupportGeometryIR` first within
`PrePass::SupportGeometry`, ahead of any `support-planner` module's
`SupportPlanIR` (see IR 9b below).

**Consumers:** `Layer::Support` modules that need coarse per-`(layer, object,
region)` outline polygons independent of organic branch planning.

`SupportGeometryIR` and `SupportGeometryKey` are defined in
`crates/slicer-ir/src/slice_ir.rs`. The IR carries support layer-height
settings and coarse outline polygons keyed by **model-layer (global) index on
the support emit schedule**, object ID, ordered `variant_chain`, and region ID:
`execute_support_geometry`
/ `build_emit_schedule` (`crates/slicer-core/src/algos/support_geometry.rs`) set
`SupportGeometryKey.global_support_layer_index` from `global_layer.index`,
emitting only at those model layers where accumulated per-object height crosses
`support_layer_height_mm`. It is not an index into a separate support-layer
grid. `u32::MAX` denotes an intermediate model-resolution layer. Two
chain-differing sources of one object occupy distinct keys — same-number
different ordered chains never collapse at this map. The ordered chain is the
shared `(priority, semantic name)` identity emitted by RegionMapping and paint
composition (IR 4; [`H-REGIONMAP`](testing/properties.md#h-regionmap)).

**Source-specific ownership vs object-wide geometry (ADR-0073).** The exact-Z
support query carries the ordered source chain in its query identity while the
geometry it answers stays object-wide: `exact-z-support-query.query` takes the
four-argument form `(object-id, region-id, variant-chain, physical-z-mm)`
(`crates/slicer-schema/wit/deps/prepass-support-geometry/prepass-support-geometry.wit`),
and `ExactZQueryService::query` / `QueryKey`
(`crates/slicer-wasm-host/src/exact_z_query.rs`) include the order-sensitive
chain in the cache identity; an empty chain is the exact identity of a
genuinely chain-less source, never a wildcard. Occupancy and the baseline
envelope remain object-wide computations over the object's world mesh;
`validate_entry` (`crates/slicer-wasm-host/src/support_aggregation.rs`)
supplies the plan's full source identity, and `TerritoryClipper`
(`crates/slicer-wasm-host/src/support_territory.rs`) enforces source-specific
territory ownership by full source key. Object-wide collision geometry is not
permission for pair-only ownership or config lookup.
The `support_top_z_distance` and `support_layer_height_mm` fields carry
resolved region/config values, rather than hardcoded constants or a literal
`0.0`.

Both layer-plan marshal legs derive `effective_layer_height` with one shared,
order-independent MAX-across-participating-objects helper. Consumers must use
the actual layer Z rather than divide by this field.

---

## IR 9a′ — SupportAnalysisIR

**Stage:** Output of `PrePass::SupportAnalysis` (host-owned; committed before
`SupportGeometryIR` / `SupportPlanIR` within the support prepass chain)

**Current schema_version: 2.1.0** (`CURRENT_SUPPORT_ANALYSIS_IR_SCHEMA_VERSION`
in `crates/slicer-ir/src/slice_ir.rs`.) Minor bump by wayfinder ticket 148:
additive `print_plane_occupancy: Vec<SupportAnalysisPrintPlaneEntry>` carrier
(object-wide model cross-sections at each layer's print plane `layer.z`, the
plane the host's `validate_entry` exact-Z occupancy gate queries), published by
the host built-in beside the midpoint-sampled `model_occupancy` and mirrored on
the WIT `support-analysis-view` as `print-plane-occupancy` (package
`2.1.0`). `#[serde(default)]`, so a pre-2.1.0 payload parses and means "no
extra carve" — the pre-2.1.0 planner behaviour exactly. Major bump by packet
`layer-module-preparation_01`: the geometry-map keys (`model_occupancy`,
`cantilever_surfaces`, `termination_surfaces`, `support_territory`) are the
widened `SupportGeometryKey` (ordered `variant_chain` added; "Field type
changed | Major (1.x → 2.0)" in the IR Versioning Contract table), and
`family_assignments` moves from the `(ObjectId, RegionId)` pair to the
chain-bearing `SupportSourceKey` — both changes alter source-selection
identity at the same owner, so one major bump covers them. Prior versions:
1.3.0 by SchemaBridgeMap ticket 19 (reopened, 2026-09-02) — additive
`support_territory` map (see below), `#[serde(default)]`, mirrored on the WIT
`support-analysis-view` as `support-territory`. Prior version 1.2.0 by packet
237 — additive `cantilever_surfaces` map, `#[serde(default)]` and host-only.
Prior version 1.1.0 by F-19 — the shape was otherwise unchanged, while
`enforced` / `blocked` became derived from sliced support-enforcer /
support-blocker modifier volumes instead of hardcoded `false`. Current
candidate population follows the manual/auto rules below. Prior version: 1.0.0
initial.)

**Producer:** The host built-in. `SupportAnalysisIR` is the strategy-neutral
host-owned input shared by all support family planners — it is produced once
and consumed read-only by every family planner, so each family sees identical
candidate and occupancy inputs. Its occupancy, feasible envelope, termination
surfaces and territory clearance are covered by
[`H-SUPPORT-ANALYSIS`](testing/properties.md#h-support-analysis), and the host
territory clip by
[`H-SUPPORT-TERRITORY`](testing/properties.md#h-support-territory).

`SupportAnalysisIR`, `SupportCandidate`, and `SupportCandidateSource` are
defined in `crates/slicer-ir/src/slice_ir.rs`. The IR carries:

Planner host-computed contact geometry is available only through
polygon-bearing `SupportAnalysisIR` candidates. Open or coplanar meshes with no
sliced region remain the legacy facet-projection shim boundary.

- `candidates: Vec<SupportCandidate>` — strategy-neutral candidates. Each
  candidate carries an `id`, its `geometry: Vec<ExPolygon>`, and a
  `source: SupportCandidateSource` (the `object_id`, `region_id`,
  `global_layer_index`, `z_units`, and ordered `variant_chain` evidence
  identifying the geometry from
  which the conservative candidate came). Each candidate also carries
  `enforced: bool` and `blocked: bool` — the enforcer/blocker annotations
  (enforcers guarantee candidate creation, not printed geometry; blockers
  mark geometry that must not receive support). Both are derived by the host
  built-in from the object's support-enforcer / support-blocker modifier
  volumes, sliced per layer via
  `slicer_core::algos::paint_segmentation::modifier_volumes::slice_modifier_volumes`.
  `blocked` is tested against the region cross-section, so it stays true for a
  candidate whose blocked part has already been subtracted away. Under manual
  `support_type`, the angle-thresholded branch is skipped and
  enforcer-covered geometry produces candidates. Under normal(auto), the
  angle-thresholded branch and any enforcer-covered geometry are both evaluated
  and their surviving contact geometry is unioned. Enforcer coverage is not
  gated by `support_type`.
- `model_occupancy: HashMap<SupportGeometryKey, Vec<ExPolygon>>` — model
  occupancy per `(layer, object, region, ordered variant_chain)` key, sampled at
  the layer **midpoint** (canonical `compute_slice_z`).
- `print_plane_occupancy: Vec<SupportAnalysisPrintPlaneEntry>` — additive
  (2.1.0) object-wide model cross-sections at each layer's **print plane**
  (`layer.z`), one entry per `(global_layer_index, object_id)`. The host
  built-in slices the object's world mesh at the plane quantized through
  `mm_to_units → units_to_mm`, which is the exact argument the aggregation
  gate's exact-Z query receives, and batches all planes per object. Support
  planners carve emitted roles against the union of this set and
  `model_occupancy`, so output is disjoint from the validated plane without
  moving `validate_entry` off it. The exact-Z query is object-wide, so this
  carrier is too.
- `cantilever_surfaces: HashMap<SupportGeometryKey, Vec<ExPolygon>>` — additive
  map mirroring `model_occupancy` keying; `#[serde(default)]` and host-only
  until a later packet projects it onto candidate geometry (packet 237 adds the
  carrier only — build-plate-covered subtraction from candidates is not yet
  modelled).
- `termination_surfaces: HashMap<SupportGeometryKey, Vec<ExPolygon>>` — the
  eligible model termination surfaces plus the build-plate termination surface.
- `shared_settings: BTreeMap<String, String>` — shared support settings
  consumed by all families.
- `baseline_feasible_envelope: Vec<ExPolygon>` — the conservative baseline
  feasible envelope before any family-specific tightening.
- `family_assignments: BTreeMap<SupportSourceKey, String>` — the deterministic
  per-source family assignment, keyed by the full source origin
  `(object_id, region_id, ordered variant_chain)` via `SupportSourceKey`
  (`crates/slicer-ir/src/slice_ir.rs`; the key deliberately carries no layer
  coordinate, per ADR-0073). Two chain-differing regions of one object receive
  independent assignments.
- `support_territory: HashMap<SupportGeometryKey, Vec<ExPolygon>>` — the XY
  territory owned by each minted modifier sub-region, keyed by the widened
  `SupportGeometryKey`
  `(global_layer_index, object_id, modifier_sub_region_id, variant_chain)`. The
  value is the
  modifier mesh's full cross-section at the layer Z, sliced per layer exactly
  as `split_modifier_sub_regions_for_prepass` slices it (so the FNV id from
  `slicer_ir::modifier_sub_region_id` matches the region map byte-for-byte)
  and deliberately NOT clipped by the model — support lives in the free air
  under it. Base regions get no entry. Consumers derive own/foreign through
  `SupportAnalysisView::territory_partition` and apply one clip rule: a
  sub-region body keeps `roles ∩ own`; a base-region body keeps
  `roles − inflate(foreign, clearance)` with the clearance published in
  `shared_settings["support_territory_clearance_mm"]` (the resolved support
  line width). The tree planner also folds foreign territory into its
  collision ladder so avoidance routes around it; the traditional planner
  clips its carry; host aggregation re-applies the rule and reports the trim
  as Info diagnostic 1205 instead of rejecting both families (DEV-165).

**Determinism:** `family_assignments` is a `BTreeMap` keyed by the full source
origin `SupportSourceKey`, so per-source family assignment is deterministic and
stable across identical inputs, and chain-differing rows never collide.
Every ordered `variant_chain` in these keys is the shared `(priority, semantic
name)` identity from RegionMapping and paint composition, never re-sorted (IR 4;
[`H-REGIONMAP`](testing/properties.md#h-regionmap)).
Identical PrePass inputs must produce byte-identical `SupportAnalysisIR`.

**Merge/admission keys (ADR-0073, as implemented in
`crates/slicer-wasm-host/src/support_aggregation.rs`).** Host merging of
same-family contributions (`union_same_family_entries`) keys the declared
identity `(family_id, global_layer_index, object_id, region_id, variant_chain,
anchor_z)` — every former dimension retained, with the ordered chain added as
one more dimension. Admission at the aggregation seam
(`try_aggregate_support_plans_with_policy`) keys the conflict/admission
identity on the full source origin
`(global_layer_index, object_id, region_id, variant_chain)`: entries for two
chain-differing regions of one object never collapse into one row, and repeated
identities within one family combine into exactly one retained entry.
`check_ownership` resolves the owner by the full source key and admits an entry
only when the assigned family matches the entry's `family_id` AND the producing
module's manifest claims hold `support-family:<family_id>` — default-deny
ownership, never arrival-order arbitration; violations drop the entry with
diagnostic code `1206` (or abort under `FamilyConflictPolicy::Fail`).

---

## IR 9b — SupportPlanIR

**Stage:** Output of `PrePass::SupportGeometry` (optional; only present when a
`support-planner` module is loaded)

**Current schema_version: 2.3.0** (`CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION` in
`crates/slicer-ir/src/slice_ir.rs`). Minor bump 2.3.0 by packet
`layer-module-preparation_01` adds the additive `#[serde(default)]` ordered
`SupportPlanEntry.variant_chain` carrier: each plan entry keeps the full source
origin `(object_id, region_id, ordered variant_chain)` its geometry was
planned for, and the chain serializes explicitly (`[]` round-trips; an empty
chain is the exact identity of a genuinely chain-less source, never a
wildcard). Prior 2.2.0 added the per-point `SupportPlanSkeleton.wall_counts`
carrier as an additive minor bump. The prior 2.0.0 major bump by packet 220
made the breaking structural support-family migration: branch extrusion paths
were removed; no planner emits nozzle-width `ExtrusionPath3D` paths into this
IR. Prior versions: 1.0.0 → 1.2.0 (packet 119) → 1.3.0 (packet 124). Packet
238c added the base-interface minor bump.

**Producer:** A module holding the `support-planner` claim on `PrePass::SupportGeometry`;
guests of `PrePass::SupportGeometry` emit `SupportPlanIR` via `run-support-geometry`;
the host built-in commits `SupportGeometryIR` first within the same stage
(e.g. the bundled `com.core.tree-support-planner` module — implementing both the classic `TreeSupport.cpp` engine (`drop_nodes`/`smooth_nodes`) and the organic `TreeSupport3D.cpp` + `TreeModelVolumes.cpp` engine (`organic::plan_organic_tree`, porting canonical `generate_tree_support_3D`)).

**WIT producer boundary:** the plan crosses the boundary through the
`slicer:prepass-support-geometry@2.1.0` package's `support-plan-entry` record
(which carries the exact ordered `variant-chain` field alongside the rest of
the entry), a breaking in-place migration from the packet-220 shape rather
than an additive parallel package — see `docs/03_wit_and_manifest.md` and the
packet-220 design's resolved Q2. The package itself took the matching
`1.0.0 → 2.0.0` major bump because the entry record's widening changes the
guest-visible encoding.

**Consumers:** `Layer::Support` modules that declare `SupportPlanIR` as a read in
their manifest (notably `tree-support`). Modules whose algorithm is inherently
per-layer (e.g. `traditional-support`'s scan-line filler) intentionally do not
read this IR.

`SupportPlanIR`, `RaftPlan`, and `SupportPlanEntry` are defined in
`crates/slicer-ir/src/slice_ir.rs`. The plan is structural and universal: it
carries no printable nozzle-width paths. Every `SupportPlanEntry` addresses its
full source origin — it carries the exact ordered `variant_chain`, so
chain-differing sources of one object stay distinct at the generation, query,
aggregation-admission and output boundaries and are never merged into one row
there (ADR-0073).
An entry's owning family is
`SupportAnalysisIR::family_assignments` at the entry's full source key
`SupportSourceKey { object_id, region_id, variant_chain }`, and the producing
module must hold the `support-family:<family_id>` claim; otherwise the host
drops the entry at the support-plan merge point.
The prepass commit-seam duplicate guard
`SupportPlanIR::duplicate_region_identity`
(`crates/slicer-ir/src/slice_ir.rs`; enforced by
`Blackboard::commit_support_plan` in
`crates/slicer-runtime/src/blackboard.rs`) is intentionally UNCHANGED and
chain-independent (per ADR-0073): one committed entry per
`(global_layer_index, object_id, region_id)`; two rows sharing that triple
reject the commit with `BlackboardError::DuplicateSupportPlanEntry` regardless
of their chains. The full-origin admission identity at the host aggregation
seam (`try_aggregate_support_plans_with_policy`,
`crates/slicer-wasm-host/src/support_aggregation.rs`) is the boundary that keys
chain-differing rows apart
(`(global_layer_index, object_id, region_id, variant_chain)`), and it never
collapses them into one row.
Each entry carries:

- `family_id` — the support family this entry belongs to.
- `demand_ids` — the source demand identities the entry satisfies.
- `body_ids` — the structural body identities the entry contributes to.
- `variant_chain` — the exact ordered `(paint_semantic_name, PaintValue)` chain
  of the source region the entry was planned for (additive carrier of the
  2.3.0 minor bump).
- `anchor_layer_index: u32` and `anchor_z: i64` — the anchor layer index and
  its Z (in repository units) that place the entry's geometry.
- `roles: Vec<SupportPlanRoleRegion>` — structural universal roles, each a
  semantic `ExPolygon` region: `SupportBody`, `TopInterface`,
  `BottomInterface`, `BaseInterface`, and `RaftRelated`. `BaseInterface` is
  carried through WIT, both marshal legs, planner attribution, renderer
  emission, and the `SupportBaseInterface` G-code role.
- `skeleton: Option<SupportPlanSkeleton>` — optional structural skeleton
  metadata for organic families. Its parallel `points` and `wall_counts` lists
  have identical lengths; each count is `0` for a plain node or at least `1`
  when that point requires extra walls. The paired-vector rule is owned by
  `SupportPlanSkeleton::{try_new, validate, points_with_wall_counts}`
  (rust-audit-remediation_11_layer-and-parallel-vec-invariants) rather than
  assumed unconditionally at decode time: `try_new` is the sanctioned
  producer, `validate` the checked reader for skeletons built by struct
  literal or deserialization (a malformed document still decodes — no schema
  version moves — and then fails `validate`), and `points_with_wall_counts`
  pairs the two lists by zip so a reader cannot index past the shorter one;
  the host marshal ingress sites call `validate` and map the typed
  `ParallelVecLengthMismatch` into their own error prefixes.
- `capabilities: Vec<String>` and `provenance: Vec<String>` — capability
  declarations and provenance attribution.
- `decline_reason: Option<SupportPlanDeclineReason>` — a structured
  declined-candidate reason (`DeclinedPolicy`, `NoRoute`, `Blocked`,
  `UnsupportedMode`) when the entry is a declined/unroutable candidate.

Entry layer indices remain `i32` for historical reasons. The positive raft band
uses non-negative indices `0..support_raft_layers-1`, followed by model layers.
Negative values are reserved for deterministic off-grid support rows and are
not a raft marker.

`raft_plan` is emitted as `Some(RaftPlan)` when the support planner receives a
positive `support_raft_layers` value. It mirrors the raft configuration only;
raft polygons and raft infill are carried through the additive 240b raft
substrate.
The current support planner emits no negative raft-prefix entries.

#### Support renderer flow and planner contract (normative)

Body density is `min(1, flow_spacing / (base_pattern_spacing + flow_spacing))`;
top and bottom interface densities use analogous formulas. `flow_spacing` uses
resolved line width plus effective layer height, and resulting pitch is never
below extrusion width. Non-positive interface flow falls back to the canonical
default ratio. Planner radius is bounded to `0.4–10.0 mm`; positive
top-interface layers raise radius to base. A negative bottom-interface count
mirrors top, otherwise the bottom count is explicit; locked top=2/bottom=2
interface-block behavior is preserved.

`anchor_z` is the declared support print plane. With
`independent_support_layer_height = true`, canonical pitch-derived off-grid
planes are permitted; otherwise the associated object layer Z is copied.
`anchor_layer_index` remains the nearest object-layer anchor. Enabled coarse
support may emit off-grid planes using family-specific `dist`/`n` stepping,
preserves genuine interface entries, and selects coarse versus finer derivation
per contiguous object/region bracket.

Synthesized entries select the nearest surviving at-or-below source within the
run, prefer non-interface memberships, rewrite cloned roles to `SupportBody`,
preserve genuine interfaces, assign `anchor_layer_index` by nearest Z with
lower-index tie-break, and deduplicate only synthesized candidates by full
source identity plus `anchor_z`. Coarse-range entries bypass traditional
`support_step` decimation only for qualifying bracket pairs; outside-range rows
retain decimation. Pitch `0.0` retains object-grid behavior, and finer-direction
derivation is unchanged.

**Consumption pattern — tree-support precedence:**

For each `(layer, object, region)` reached during `Layer::Support` dispatch, a
plan-aware module must:

1. Look up `SupportPlanIR.entries` matching the exact full source identity
   `(layer, object_id, region_id, ordered variant_chain)` (e.g. via the
   specialist `support-query-view`'s 3-key `support-plan-entries` read on the
   wasm leg, or the SDK's
   `PaintRegionLayerView::support_plan_entries_for(object_id, region_id,
   variant_chain)` accessor on the native leg, `crates/slicer-sdk/src/traits.rs`
   — the match is exact over full source identity; a pair-only or
   chain-ignored lookup is never a fallback).
2. If at least one entry's `roles` is non-empty: emit those structural regions
   directly with `ExtrusionRole::SupportMaterial` and skip the per-layer filler
   for that region.
3. Otherwise: emit no output for that region. `tree-support` skips regions with
   no plan entries — a missing entry means the demand was declined, and it is not
   resurrected with the legacy grid-MST filler.

**Tree family roles (packet 221).** For the tree family, `tree-support-planner`
emits structural `SupportPlanIR` roles — support body / interface — carrying
`family_id` attribution, which the `tree-support` renderer consumes for
plan-aware `Layer::Support` output.

**Traditional family roles (packet 222).** For the traditional family,
`traditional-support-planner` emits structural `SupportPlanIR` roles — support
body / interface — carrying `family_id` attribution, which the
`traditional-support` renderer consumes for plan-aware `Layer::Support` output.
The renderer emits only the planner's polygons; disabled or declined inputs
produce no fallback support paths.

This ordering means regions without plan entries produce no tree-support output;
organic multi-layer branch geometry is emitted only where the planner supplies
entries.

**Determinism:** Identical PrePass inputs must produce byte-identical
`SupportPlanIR` (`entries.len()`, every entry's `roles.len()`, every
endpoint coordinate, and the optional raft configuration). The host-side
prepass ceremony round-trips this via
the `support_planner_is_deterministic_across_runs` test.

### `ModuleAccessAudit.diagnostics` (Normative — Packet 118)

`ModuleAccessAudit` (`crates/slicer-scheduler/src/validation.rs`) records the
runtime read/write paths a prepass module exercised during its most recent
invocation, plus the batched host-service calls and typed diagnostics it
emitted. The diagnostic field was added in Packet 118 to carry the prepass
diagnostic channel defined in `docs/adr/0010-typed-diagnostic-channel.md`
from the host into the scheduler audit surface.

`ModuleAccessAudit` is defined in
`crates/slicer-scheduler/src/validation.rs`. It records the module ID, runtime
read/write paths, batched host-service calls (`batch_calls: Vec<(String, u32)>`
— one entry per batch, added with ADR-0049's batched host services), and FIFO
typed diagnostics. Scheduler validation compares
only the runtime read/write paths; the other fields remain observability
channels.

The `diagnostics` field has the following contract:

- **FIFO ordering.** The host (`WasmRuntimeDispatcher::dispatch_prepass_call`
  in `crates/slicer-wasm-host/src/dispatch.rs`) drains the per-call thread-local
  diagnostic stash once and pushes the entries onto `ModuleAccessAudit.diagnostics`
  in the order the guest emitted them. The order is preserved end-to-end:
  guest `push-diagnostic` → `HostExecutionContext.diagnostics` →
  `PrepassStageRunner::last_diagnostics` → `ModuleAccessAudit.diagnostics`.
- **Not used by scheduler validation.** Pass 11 (`UndeclaredAccess`)
  compares only `runtime_reads` and `runtime_writes`. `diagnostics` is
  surfaced for the host's own log/metrics pipeline; it does not influence
  startup validation outcomes.
- **Empty when the module emits no diagnostic.** A module that does not call
  `push-diagnostic` produces a `Vec::new()`. The field is not optional.
- **Type mirror.** Entries are `slicer_ir::Diagnostic` (see
  `crates/slicer-ir/src/stage_io.rs`); the host converts from the WIT
  `diagnostic` record to `slicer_ir::Diagnostic` at the
  `pm::HostSupportGeometryOutput::push_diagnostic` boundary in
  `crates/slicer-wasm-host/src/host.rs` so the audit never sees WIT types.
  The severity field is `slicer_ir::DiagnosticSeverity`
  (`{Trace, Debug, Info, Warn, Error}`), the rust-mirrored 1:1 mapping of
  the WIT `severity-level` enum (see
  `03_wit_and_manifest.md` § "`support-geometry-output.push-diagnostic`").

This adds a typed `Vec` field; the existing `runtime_reads` and `runtime_writes`
shape and the pass-11 comparator are unchanged. Packet 118 does not introduce a
generic all-prepass method, does not add a `SupportPlanIR` field, and does not
change fatal-error behaviour.

---

## IR 9c — SeamPlanIR

**Stage:** Output of `PrePass::SeamPlanning` (optional; only present when a
`seam-planner` module is loaded — packet 23-rev1).

**Producer:** A module holding the `seam-planner` claim. Runs in the **late
prepass phase** — after `PrePass::PaintSegmentation` (a host builtin that
commits the paint-split `SliceIR`) — because its declared reads include
`RegionMap` (`crates/slicer-runtime/src/prepass.rs`,
`required_slots("PrePass::SeamPlanning")`). `STAGE_ORDER`
(`crates/slicer-scheduler/src/execution_plan.rs`) lists `SeamPlanning` before
`PaintSegmentation` as the canonical ordering registry; the runtime's
early/late phase split is what settles the actual execution order. Seam-plan
entries are therefore keyed on the paint-split region identity, including the
full `variant_chain`.

**Consumers:** `Layer::PerimetersPostProcess` modules holding the
`seam-placer` claim. Advisory — may fall back to per-layer scoring. A region
whose exact `(layer, object_id, region_id, variant_chain)` has no entry gets
no injected seam (degraded path), never the seam chosen for a different
paint variant.

**schema_version: 1.1.0** (`CURRENT_SEAM_PLAN_IR_SCHEMA_VERSION`; packet 178
added additive `variant_chain` propagation through harvest (the field already
exists on `RegionKey`) and bumped the minor version per the schema versioning
policy in `docs/11`.)

`SeamPlanIR`, `SeamPlanEntry`, `SeamPosition`, and `ScoredSeamCandidate` are
defined in `crates/slicer-ir/src/slice_ir.rs`. Entries are keyed by the full
`RegionKey`, including `variant_chain`; duplicate full keys are rejected at
commit. Seam positions and scored candidates use millimeter-valued
`Point3WithWidth` coordinates.

`SeamPlanEntry.chosen_candidate` is consumed via
`PerimeterRegionView.resolved_seam` so the apply-stage module (seam-placer)
operates on a pre-resolved seam without rescoring.

**Identity validation (Normative — packet 178):** seam-plan harvest validates
every `RegionKey` component — `global_layer_index`, `object_id`, `region_id`,
and `variant_chain`. Unsupported or malformed variant-chain values (including
Custom paint values, see § "`PaintValue::Custom` on module outputs") produce a fatal
structured contract error and prevent `SeamPlanIR` commit; identity failure is
a contract error, never a best-effort drop.

---

### Lightning legacy IR retirement

The legacy path is retired. Lightning planning runs inside the selected
`com.core.lightning-infill` artifact during `prepare_print`, from typed committed
regions, region configs, and the layer plan. One module-private
`lightning-layer-{global_layer_index}` piece is published per schedule layer;
ordinary `Layer::Infill` consumers require and decode their own layer's piece
with the module's decoder.

The host `commit_lightning_tree_ir_builtin` producer, `PrePass::LightningTreeGen`
and its `STAGE_ORDER` entry, `BlackboardPrepassSlot::LightningTreeIR`, and
`BlackboardError::LightningTreeGeneration` are deleted. So are public
`LightningTreeIR`/`LightningTreeEntry`/`CURRENT_LIGHTNING_TREE_IR_SCHEMA_VERSION`,
the `lightning-tree-segments` WIT method and the whole `slicer:lightning-queries`
package, and the SDK `lightning_tree_segments_for`/`with_lightning_tree_ir`
accessors. Plan types live only as module-private `KernelPlan`/`PlanEntry`, never
public IR; IR 9d is retired.

The [`H-LIGHTNING-SEEDS`](testing/properties.md#h-lightning-seeds) and
[`H-LIGHTNING-TREES`](testing/properties.md#h-lightning-trees) properties live in
the `lightning-infill` module-private kernel
(`modules/core-modules/lightning-infill/src/kernel/`), gated by the module's
`property_testing` feature and executed through `cargo xtask test --properties`.
They are delegated module coverage, not a host prepass.

This records behavioural equivalence to the pre-migration producer: ownership
moves with no intended output change, not a canonical-parity claim. The recorded
Gate A/B outcomes remain unchanged.

---

## IR 10 — LayerCollectionIR

**Stage:** Output of `Layer::PathOptimization`
**Current schema_version: 1.5.0** (authoritative source: `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` in `crates/slicer-ir/src/slice_ir.rs`). Introduced at 1.0.0; packet 62 added the additive `LayerCollectionIR.point_annotations: Vec<EntityPointAnnotation>` entity-keyed mid-path annotation side table (ADR-0080), bumping 1.4.0→1.5.0; packet 244 added the additive `ExtrusionPath3D.order_lock: Option<u64>` field (optional per-path ordering lock tag; `None`/absent preserves pre-1.4.0 behavior; local tags (bit 63 clear) are remapped to layer-unique global tags (bit 63 set) at host output boundaries), bumping 1.3.0→1.4.0; packet 226 added the additive `ExtrusionPath3D.tool_index: Option<u32>` authored-coloring carrier (ADR-0058), bumping 1.2.0→1.3.0 — additive semver-minor, the field is `#[serde(default)]` so pre-1.3.0 serialized fixtures still parse and deserialize to `None` (host-resolved region tool, i.e. unchanged behaviour); packet 125 added the additive `PrintEntity.tool_index: u32` field (region_id↔tool split), bumping 1.0.0→1.1.0; packet 189 added the additive `LayerCollectionIR.speed_profiles: Vec<EntitySpeedProfile>` side table (per-point speed-factor carrier), bumping 1.1.0→1.2.0. Packet 39 earlier renamed `TravelMove.entity_idx: u32` → `entity_id: u64` and added `entity_id: u64` on `PrintEntity`, decoupling travel anchors from positional indices so finalization-stage entity insertion no longer invalidates anchors (these landed without bumping the constant beyond 1.x).
Host order-lock conformance (packet 21, no schema change): a local tag is remapped per local tag (every path of a contiguous local-tag run receives one fresh global tag; a local tag that reappears after its run ended is rejected as not contiguous), and `order_lock` is remapped and validated over all four `InfillRegion` extrusion vectors: `sparse_infill`, `solid_infill`, `ironing` and `internal_bridge_infill`. Validation treats each maximal run of equal tags as one block and requires the replacement to keep it contiguous with identical points and one common tag. `FinalizationOutputBuilder::apply_to` still remaps one entity at a time, so a multi-path block minted at that boundary is split per path (ticket 263).

**Finalization guest read access (packet 56, no IR schema change):**
`LayerCollectionIR.travel_moves`, `retracts`, `speed_profiles` and
`annotations` are now exposed read-only to finalization guests through the
`layer-collection-view` WIT accessors (`travel-moves`, `retracts`,
`speed-profiles`, `annotations`, package
`slicer:finalization-layer-finalization@1.3.0`). The IR struct layout and
schema version are unchanged; the seam is additive on the WIT package only.

Tested serialization boundary (property charter
[`H-IR-SERDE`](testing/properties.md#h-ir-serde)): a bounded, finite, dyadic layer slice
survives both a Postcard and a finite-domain JSON round trip with entity IDs, ordering, roles,
`RegionKey` identity, `PrintEntity.tool_index`, path `tool_index`/`order_lock`, selected float
bits, travel anchors and their optional coordinate bits, `speed_profiles` factor bits and
`support_entity_identities` rows intact; integer `Point2` geometry stays exact through both
codecs including `i64::MIN`/`i64::MAX`. The actually-defaulted legacy-JSON fields are exactly
`PrintEntity.tool_index → 0`, `ExtrusionPath3D.tool_index → None`,
`ExtrusionPath3D.order_lock → None`, `LayerCollectionIR.speed_profiles → []`,
`LayerCollectionIR.point_annotations → []` and
`LayerCollectionIR.support_entity_identities → []`; omission of the required `entity_id`, a
mistyped ID, or a JSON `null` in a required numeric field is rejected. Omission defaults are a
**JSON map-compatibility** guarantee, not a claim that serde can recover an arbitrary truncated
Postcard sequence. Nonfinite `ConfigValue`/scalar serialization may produce `null` and is never
credited as a lossless successful JSON round trip; Postcard exceptional-bit coverage is
representation-only and does not certify such values as valid model input.

**Ownership lifecycle — three phases:**

1. **During parallel per-layer execution:**
   `Layer::PathOptimization` produces a **complete, self-consistent**
   `LayerCollectionIR` for its layer. All entities are ordered, all z-hops
   and intra-layer tool changes are resolved. Nothing is left partially
   populated for a later stage to finish. The completed struct is written
   into the Blackboard's `layer_outputs: Vec<Option<LayerCollectionIR>>`
   slot (one slot per global layer index; see `Blackboard` in
   `crates/slicer-runtime/src/blackboard.rs`). Each slot is written exactly
   once by the thread that processed that layer — no mutex required.

2. **After the rayon join — `PostPass::LayerFinalization`:**
   Ownership of all `LayerCollectionIR` values is **moved out of the
   Blackboard** into a plain `Vec<LayerCollectionIR>` owned by the
   finalization executor. The `layer_outputs` vector in the Blackboard
   becomes unreachable at this point. The finalization executor holds
   exclusive mutable ownership of the `Vec` and is single-threaded — no
   `RwLock` or `Mutex` is needed. Finalization modules may append entities
   to existing layers or insert new synthetic layers (e.g. wipe tower
   slices). The stage mutates that vector in place
   (`execute_layer_finalization_owned`) instead of cloning a rollback
   snapshot: a fatal module or validation error aborts the stage and the
   working collection is dropped with the error, which is unobservable in
   production because the slice aborts there.

3. **After finalization — `PostPass::GCodeEmit` onward:**
   The `Vec<LayerCollectionIR>` is **moved by value** into
   `execute_postpass` (`execute_postpass_with_owned_capture`), reconciled in
   place, and passed to `GCodeEmitter::emit_gcode_owned`, which consumes it.
   GCodeEmit reads it sequentially and the collection is dropped exactly once
   inside that bracket. The visual-debug capture sinks are the one path that
   keeps the collection afterwards: they take the borrowed
   `execute_postpass_with_capture` entry point, whose copy is moved into the
   capture instead of being cloned again.

**Consequence for module authors:**
A module in `PostPass::LayerFinalization` receives a mutable view of the
full layer sequence. A module in any per-layer stage receives only the
current layer and cannot see or modify any other layer's `LayerCollectionIR`.

**`global_layer_index` is a row identity, not a `Vec` position
(rust-audit-remediation_11_layer-and-parallel-vec-invariants):** a synthetic
insert (`MergeOp::InsertSynthLayer` in `FinalizationOutputBuilder::apply_to`,
`crates/slicer-sdk/src/traits.rs`) shifts every row at or after its insertion
position up by one — the row's `global_layer_index` and each shifted
`PrintEntity.region_key.global_layer_index` are re-stamped by
`slicer_ir::layer_index::renumber_rows_for_insert`, which pre-validates every
touched index with `checked_add` (no wrap, no partial shift, no duplicate) and
returns the index the inserted row takes (`predecessor + 1`). Two rows may
intentionally share an index: `synthesize_anchored_rows` gives a solo off-grid
row the following `Model` row's index (ADR-0059), and the shift-by-one
preserves that sharing (`[0, 1, 2, 2]` becomes `[0, 1, 2, 3, 3]`) rather than
renumbering to dense positions. Row lookups resolve by `global_layer_index`
identity, never by `Vec` position.

**Recorded-op addressing is identity-based
(rust-audit-remediation_11_layer-and-parallel-vec-invariants):** `apply_to`
carries a `pub(crate) RecordedLayerAddress` that stores the predecessor
`global_layer_index` identity of each synthetic insert (not vec positions or
insert counts) and resolves a recorded `layer`/`idx` field chronologically
with strict `cur > predecessor → checked_add(1)`, returning `Option<u32>` so
overflow fails closed instead of wrapping to layer `0`. `MergeOp::InsertSynthLayer`
resolves `idx` as a pre-insert predecessor identity, finds the row's current
position by identity lookup, derives `insert_pos`, and notes the predecessor
identity. `ModifyEntity`, `SortLayer`, `InsertEntityAt`, `SetEntityOrder`, and
the annotations loop all resolve before identity lookup. Unknown or overflowing
identities fail closed with no mutation; `SortLayer` alone retains its
pre-existing unknown-layer zero-mutation no-op as an explicit documented
exception. Existing dense fixtures and intentional ADR-0059 index sharing remain
covered, and the `ac16_` matrix exercises every op and annotations on
gapped/shared fixtures plus `u32::MAX` overflow at every resolver call site.

**Shared-pair insert collisions are rejected before mutation (AC-17):** when
the row at the insert position already shares its predecessor's
`global_layer_index` (the `[0, 1, 1]` shape), `renumber_rows_for_insert`
returns `LayerRowIndexError::SharedPairCollision` before any write and the SDK
maps it to `FinalizationApplyError::SharedPairCollision` — atomic: no row's
index changes and the vec length is unchanged. Intentional sharing away from
the insert boundary remains valid.

**Legacy synthetic-layer drain (AC-12..AC-15, AC-18):** the legacy
`insert_synthetic_layer(z, paths)` builder surface stores entries on
`FinalizationOutputBuilder.synthetic_layers`, which `apply_to` does not
consume. A host-only `pub(crate)` helper
`finalization_drain::append_legacy_synthetic_layers`
(`crates/slicer-wasm-host/src/finalization_drain.rs`) drains those entries
incrementally after `apply_to` returns `Ok`. Empty synthetic input is a no-op
(`Ok(0)`, layers untouched). An empty layer collection starts at index `0`
without calling the insert-after helper; each entry appended to a nonempty
collection uses `insert_pos == layers.len()` via `renumber_rows_for_insert`,
which shifts no existing row and returns `last.global_layer_index + 1` with
checked overflow. A non-mutating preview walks the whole batch in per-entry
order before the first push, so a later entry's row overflow or ID exhaustion
leaves the direct helper caller's entire layer vec unchanged.
Entity IDs allocate above the collection-wide max (computed across all rows
after `apply_to`), sequential in `topo_order` within each appended row, with
checked whole-batch `u64` exhaustion (`IdExhausted` before any row is appended,
including rows for earlier entries) and disjoint ranges across multiple appends. Legacy appends carrying an
`order_lock` path are rejected (`OrderLockPresent`) because post-`apply_to`
appends bypass the order-lock globalization that `apply_to` performs at its
end (AC-18). Both the native leg
(`crates/slicer-wasm-host/src/marshal/native.rs`
`commit_native_finalization_response`) and the WASM leg
(`crates/slicer-wasm-host/src/dispatch.rs` `apply_finalization_pushes`)
extract the legacy synthetic layers before `apply_to` consumes the builder and
drain afterward through the same helper, returning identical normalized
`FatalModule` errors and leaving caller layers unchanged on failure (AC-13).
The real two-leg parity matrix — dense, ADR-0059 shared-index, gapped,
composed recorded-insert + legacy-append, empty, multiple appends, overflow —
plus order-lock and ID-exhaustion error parity is proven by
`crates/slicer-wasm-host/tests/contract/finalization_legacy_drain_parity_tdd.rs`
(AC-14).

**Known limitation:** legacy appends stay after all recorded ops regardless of
emission order. Read-back simulation, id-rule hoist, and `LayerRowIndexError`
`Display` reword remain follow-up findings only.

**`speed_profiles` length rule (rust-audit-remediation_11_layer-and-parallel-vec-invariants):**
each `EntitySpeedProfile` row's `factors` list is parallel to its entity's
`path.points`, and that length agreement has a single owner in
`crates/slicer-ir/src/slice_ir.rs`: `EntitySpeedProfile::for_entity` is the
sanctioned producer and `EntitySpeedProfile::validate_for` the checked reader
(for profiles built by struct literal or deserialization).
`FinalizationOutputBuilder::apply_to`'s `SetPointSpeedFactors` arm routes its
length rejection through `EntitySpeedProfile::validate_for` while keeping its
existing `Err` shape and atomicity — on a mismatch nothing lands, neither the
`speed_profiles` row nor the entity's whole-entity `path.speed_factor`.

**`point_annotations` side table (packet 62, ADR-0080):**
`LayerCollectionIR.point_annotations: Vec<EntityPointAnnotation>` carries
mid-path `Raw`/`Comment` annotations keyed by `entity_id`
(`EntityPointAnnotation { entity_id: u64, point_index: u32, kind:
LayerAnnotationKind }`, `#[serde(default)]`). Emitted in push order by
`DefaultGCodeEmitter::emit_instance`: before each kept `Move` whose original
point index is `k`, every annotation whose `point_index` lies in `(previous
kept index, k]` is emitted; annotations past the last kept index flush after
the entity's last move, before the after-entity retract/travel block. A point
pruned by `simplify_and_prune_indices` therefore rolls its annotation forward
to the first kept index `>= point_index`. `partition_instance_rows` filters
the table by kept `entity_id`, like `speed_profiles`.

<!-- VERIFY: LayerCollectionIR.global_layer_index and the positive raft band
     are both `u32`-indexed in crates/slicer-ir/src/slice_ir.rs. SupportPlanEntry
     retains `i32` for historical reasons because deterministic negative
     indices can identify off-grid support rows; those negatives are not raft
     layers and are not representable in LayerCollectionIR. -->

The canonical definitions of `LayerCollectionIR`, `PrintEntity`,
`TravelMove`, `EntitySpeedProfile`, `ToolChange`, `ZHop`, and
`ExtrusionRole` live in `crates/slicer-ir/src/slice_ir.rs`. The structs'
doc comments there carry the packet-39 /
packet-125 / packet-189 contracts summarized in the ownership lifecycle
above; read them from source rather than from a copy here.

### anchored entity IR (additive)

Anchored events are represented by the additive `AnchoredEntity` contract
beside the ordinary layer collection. Each entity has a stable `local_id`, an
`anchor_global_layer_index`, planar or Z-spanning geometry, input/output
capabilities, provenance, a mandatory extrusion role, and ordered `path_points`
carrying the same width and flow-factor metadata as `Point3WithWidth`.
`AnchoredEntityProvenance`
records the producing module and source identity needed to retain attribution.

Host commit rejects planar points outside the declared plane with
`anchored entity planar z mismatch` and retains no partial event. It rejects
Z-spanning points outside `[min_z,max_z]` with `anchored entity z-span violation`,
drops the complete entity, and never clips the path.

The host groups entities into an `OrderedEventCollection`. The collection is
an atomic ordered event: path optimization may propose an entity order within
it, but must not reorder across physical event boundaries. An
`CapabilityDerivedEventClosure` describes the stages required by the declared
capabilities, and `AnchoredEventRuntimeHooks` covers path optimization,
cooling accounting, and time accounting. These types are additive beside the
layer IR; `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` is the current constant
(1.5.0 after packet 62).

At host emission, planar anchored collections are lowered into ordinary
`LayerCollectionIR` rows at declared Z. A collection merges with an object row
when their canonical internal-unit Z difference is at most
`COORDINATE_TOLERANCE_UNITS`; otherwise the lower-Z row is emitted separately.

#### Anchored-event WIT transport

The anchored-event transport is exposed by the `Layer::AnchoredEvents` stage
through the `slicer:layer-anchored-events@1.0.0` package. Its lift rule
preserves anchored coordinates exactly: 1 unit is 100 nm, and `s64` values are
carried as `i64` with no scaling or intermediate `f32` conversion.

### Extrusion-role default priority (Normative)

`ExtrusionRole::default_priority()` returns a `u32` used by
`PostPass::LayerFinalization::push_entity_with_priority` to order entities
inserted into a layer when the inserting module does not supply an explicit
priority. Lower numbers print earlier. Added in packet 40.

Values below are ordered as they print (lowest first) and mirror
`ExtrusionRole::default_priority()` in `crates/slicer-ir/src/slice_ir.rs`.

| Role                  | `default_priority()` |
|-----------------------|----------------------|
| `Skirt`               | 0    |
| `Brim`                | 110  |
| `OuterWall`           | 1000 |
| `OverhangPerimeter`   | 1250 |
| `InnerWall`           | 1500 |
| `ThinWall`            | 1700 |
| `GapFill`             | 2000 |
| `RaftInfill`          | 50   |
| `SparseInfill`        | 3000 |
| `BridgeInfill`        | 3500 |
| `InternalBridgeInfill` | 3500 |
| `InternalSolidInfill` | 3800 |
| `BottomSolidInfill`   | 4000 |
| `TopSolidInfill`      | 4500 |
| `SupportMaterial`     | 5000 |
| `SupportBaseInterface` | 5250 |
| `SupportInterface`    | 5500 |
| `Ironing`             | 6000 |
| `WipeTower`           | 8000 |
| `PrimeTower`          | 8500 |
| `Custom(_)` (unknown) | 9000 |

When two entities share a `default_priority` (or two callers pass equal
explicit priorities), insertion order is preserved (stable sort).

### Stable entity IDs (Normative — packet 39)

- `PrintEntity.entity_id: u64` and `TravelMove.entity_id: u64` are populated
  by a single `LayerEntityIdGen` per `LayerCollectionIR`. The generator is
  per-layer and never reused across layers.
- ID `0` is the reserved "uninitialized" sentinel; valid IDs start at `1`.
- Producers in `Layer::Perimeters`, `Layer::Infill`, and `Layer::Support`
  stamp every entity at construction. Finalization (`PostPass::LayerFinalization`)
  stamps fresh IDs on entities it inserts; sorts and inserts never rewrite
  existing IDs.
- `GCodeEmit` resolves travels by building an `entity_id -> index` map per
  layer; lookup is `O(1)` per travel.
- `validate_travel_anchors(layer: &LayerCollectionIR) -> Result<(), String>`
  (`crates/slicer-ir/src/validation.rs`) short-circuits on the first dangling
  travel anchor; the error string names the offending `entity_id`.
  <!-- VERIFY: no production call site for validate_travel_anchors was found in
       crates/slicer-runtime/ or modules/ (grep 2026-08-06); it is exported from
       slicer-ir and exercised only by crates/slicer-ir/tests/ir_validation_tdd.rs.
       The prior claim that finalization invokes it before handing the layer to
       GCodeEmit is unverified. -->

### `LayerCollectionIR::default()` contract (Normative — Packet 79 fixture support)

`LayerCollectionIR` implements `Default` (an explicit impl, not a
derive). The default-field values are
load-bearing because the test-support
`LayerCollectionFixtureBuilder` (in `slicer-sdk::test_support::fixtures`)
only sets four fields explicitly (`global_layer_index`, `z`,
`ordered_entities`, `tool_changes`) and lets `Default` populate the
rest: `z_hops = vec![]`, `annotations = vec![]`, `travel_moves =
vec![]`, `speed_profiles = vec![]` (packet 189), and `schema_version =
CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION`. Because the impl is explicit,
`speed_profiles = vec![]` is written there literally.
Tests that assemble synthetic layers via the fixture builder rely on
these defaults; changing the field set or the defaulted values is a
breaking change for the fixture surface, not just the production IR.

### `SlicedRegion` builder setter semantics (Normative — Packet 79 fixture support)

`SliceRegionViewBuilder`'s shell / bridge setters (`top_shell_index`,
`top_solid_fill`, `bottom_shell_index`, `bottom_solid_fill`,
`is_bridge`, `bridge_areas`, `bridge_orientation_deg`) implement
idempotent, last-write-wins semantics. Calling a setter with the same
value twice is a no-op; calling it twice with different values yields
the final value. Unset setters preserve `SliceRegionViewBuilder::new()`
field defaults (typically `None` / `vec![]` / `false`). The contract
exists so test migrations from hand-rolled fixture helpers can be
mechanical — one builder chain call per original field assignment, no
order-dependence.

`bridge_orientation_deg` is expressed in degrees modulo 180 and converted once
from canonical radians; this packet changes its producer, not the schema/WIT
type.

### `rect_polygon` fixture helper (Normative — Packet 79 fixture support)

`rect_polygon(cx_mm: f32, cy_mm: f32, width_mm: f32, height_mm: f32) -> ExPolygon`
(in `slicer-sdk::test_support::fixtures`) constructs an axis-aligned
rectangular `ExPolygon` with vertices at
`(cx ± width/2, cy ± height/2)` in millimetres, converted to slicer
units via `mm_to_units()` (1 unit = 100 nm). Winding is
counter-clockwise (signed area > 0); `holes` is `vec![]`. This is the
canonical test fixture for rectangular shapes; production code MUST NOT
import it (it is `#[cfg(any(test, feature = "test"))]`-gated under
`slicer-sdk`).

---

## IR 11 — GCodeIR

**Stage:** Output of `PostPass::GCodeEmit`, mutated by `PostPass::GCodePostProcess`

**Current schema_version: 1.0.0** (authoritative source: `CURRENT_GCODE_IR_SCHEMA_VERSION` in `crates/slicer-ir/src/slice_ir.rs`).

The canonical definitions of `GCodeIR`, `GCodeCommand`, `RetractMode`,
and `PrintMetadata` live in `crates/slicer-ir/src/slice_ir.rs`. The
variant doc comments there carry the packet-34 / packet-54 /
packet-59 contracts summarized in the subsections below; read them from
source rather than from a copy here.

### G-code envelope blocks (Normative — packet 55)

#### CONFIG_BLOCK viewer-key contract

The `CONFIG_BLOCK` is consumed by OrcaSlicer's `ConfigBase::load_from_gcode_file`
and `GCodeProcessor::apply_config` for both the configuration-panel display and
the time/motion estimator. The fork therefore supplies the following keys:

- `printer_model` — required so OrcaSlicer's `s_IsBBLPrinter` heuristic does not default to Bambu behavior.
- `filament_density` — supplies the filament table shown in the configuration panel.
- `filament_cost` — supplies the cost estimate.
- `printable_area` — supplies the bed shape displayed by the viewer.
- `nozzle_diameter` — supplies the extruder panel data.
- `machine_max_*` — supplies the time estimator and machine-limit display; the family includes `machine_max_acceleration_extruding`, `machine_max_acceleration_retracting`, `machine_max_acceleration_travel`, `machine_max_jerk_x`, `machine_max_jerk_y`, `machine_max_jerk_z`, `machine_max_jerk_e`, and …

PNP's `ORCA_CONFIG_PADDING` table must never emit keys whose names match
`*speed*`, `*acceleration*`, `*jerk*`, or `machine_max_*`. These keys are always
fork-supplied and are never synthesized as padding.

**Block population (normative — resolved-config-view packet):** the block's
key set is no longer a raw-config dump. `ConfigSchemaRegistry::config_block_map`
(`crates/slicer-config/src/lib.rs`) projects the effective resolved config:
a key of `ResolvedConfig::to_config_map()` is emitted when it is a registry
entry without `omit_from_config_block`, or a
`ResolvedConfig::typed_field_keys()` key with no registry entry (today
`infill_type`). The registry's host channel is seeded from
`HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) — every key
the host runtime reads directly — so registered host-consumed keys are
registered before reconciliation and survive ingestion; `config_block_map`
runs over the registered `HOST_RUNTIME_KEYS` plus every module manifest's
`[config.schema]` declarations. Exactly five keys carry
`config_block = false` (`omit_from_config_block = true`) and are absent from
the block: the three `mmu_segmented_region_*` keys, `silent_mode` (it only
selects the stealth `machine_max_*` variants for the time estimator), and
`thumbnail_path`. String values are escaped per canonical
`escape_string_cstyle` (`ConfigOptionString::serialize`, OrcaSlicer
`Config.cpp`).

**Minimum-key gate (normative — packet 167; corrected by ticket 132):** the
gate is counted in **accepted pairs**, not lines. OrcaSlicer's
`ConfigBase::load_from_gcode_file` increments its `key_value_pairs` counter
only after `set_deserialize` returns without throwing, so a key canonical does
not declare contributes nothing — the block can hold 140 lines and still be
rejected. PNP pads `CONFIG_BLOCK` with `; key = value` entries until the block
holds `CONFIG_BLOCK_ACCEPTED_TARGET` (96) accepted pairs
(`serialize_config_block` in `crates/slicer-gcode/src/serialize.rs`).
`orca_config_key_is_loadable` names the classification: every PnP-emitted key
absent from canonical's `PrintConfigDef::init_common_params` +
`init_fff_params` is listed in `ORCA_CONFIG_REJECTED_KEYS` with its measured
evidence, and the `CONFIG_BLOCK` canaries fail if the emitted rejected set
diverges from that list in either direction. `ORCA_CONFIG_PADDING` is disjoint
from the assembled `ConfigSchemaRegistry`, so a hardcoded row can never shadow
a real effective value; the residual rows cover keys nothing in-tree declares,
and each names a key the loader accepts. Cosmetic padding must not fabricate
motion or machine-limit values — a padding key may only be a key
the viewer's `GCodeProcessor` does not feed into
motion/time computation (pattern/enum/toggle/count/geometry-cosmetic keys
such as `sparse_infill_pattern`, `ironing_type`, `fuzzy_skin_mode`), and any
retained cosmetic padding key uses the corresponding OrcaSlicer upstream default
value per
`docs/ORCA_CONFIG_REFERENCE.md`.

When `raw_config` lacks `printer_model`, PNP emits
`; printer_model = Generic PNP Printer`. This synthesis uses the same
deduplication path, `emit_config_kv` plus `BTreeSet<String>`, so a fork-supplied
value always wins.

`gcode_flavor` is a real honored key, not cosmetic padding. It supports five
values: `marlin` (default), `marlin2`, `klipper`, `reprapfirmware`, and
`repetier`; the dialect is implemented in `crates/slicer-gcode/src/flavor.rs`
(packet 171) and echoed in the `CONFIG_BLOCK` between `; CONFIG_BLOCK_START`
and `; CONFIG_BLOCK_END`. Unknown values fall back to `marlin` with a
`log::warn!`.

##### G-code dialect variants (Normative — packet 171)

The five `gcode_flavor` values select per-flavor command spellings in
`crates/slicer-gcode/src/flavor.rs`, ported from canonical `GCodeWriter.cpp`
(`set_temperature`, `set_acceleration_internal`, `set_jerk_xy`,
`set_junction_deviation`, `set_pressure_advance`, and
`supports_separate_travel_acceleration`). Divergent spellings:

- **Temperature (`GCodeCommand::Temperature`):** RRF (`reprapfirmware`)
  emits `G10 P<tool> S<celsius>`, appending `M116` on `wait: true` —
  never `M104`/`M109`. The other four flavors emit `M104`/`M109` with
  `T<tool> S<temp>`.
- **Acceleration:** Marlin emits `M204 S<accel>`; Marlin2 and RRF emit
  `M204 P<accel>`; Repetier emits `M201 X<accel> Y<accel>`. Separate
  travel acceleration (`supports_separate_travel_acceleration`) is
  supported by exactly Repetier, Marlin2, and RRF; Marlin and Klipper
  have no separate form.
- **Jerk and junction deviation:** jerk is `M205 X.. Y..` for Marlin,
  Marlin2, and RRF, `M207 X..` for Repetier, and Klipper's
  `SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=..`; junction deviation
  (`M205 J..`) is Marlin2-only.
- **Pressure advance:** Marlin/Marlin2 `M900 K..`, RRF `M572 D0 S..`,
  Repetier `M233 X.. Y..`, Klipper `SET_PRESSURE_ADVANCE ADVANCE=..`.

Uniform across all five flavors: fan (`M106 S`), tool-change (`T<n>`),
extrusion-mode (`M82`/`M83`), firmware-retract (`G10`/`G11`), and
bed-temperature (`M140`/`M190`) commands — divergences exist only in flavors
outside the supported five.

Packet 169-time-estimator-slice-stats depends on this contract when constructing
fork-realistic machine-limit fixtures.

`PostPass::GCodeEmit` wraps the per-layer command stream in four canonical
envelope blocks. Block sentinels and ordering are part of the wire-format
contract — frontends and post-processors parse these tokens.

**Envelope sequence (top to bottom of the `.gcode` output):**

```text
; HEADER_BLOCK_START
;   <semicolon-prefixed metadata lines: model name, layer count, filament
;    used, max Z, slicer version, etc.>
; HEADER_BLOCK_END
; THUMBNAIL_BLOCK_START                          (only when --thumbnail set)
;   <inner-framed entries: `; <tag> begin <W>x<H> <len>` / `; <tag> end`,
;    Base64 bodies wrapped at 78 chars/line each prefixed with "; ">
; THUMBNAIL_BLOCK_END
; ; <per-role width comments, e.g. "; outer_wall_width = 0.42">
<machine_start_gcode expanded — packet 59>
M83  (or M82 — packet 54)
<per-layer ;TYPE: blocks with G1/G0 moves>
<machine_end_gcode expanded — packet 59>
; CONFIG_BLOCK_START
;   <serialized ResolvedConfig as `; key = value` per line>
; CONFIG_BLOCK_END
```

**Block-ordering rules (normative):**

1. `HEADER_BLOCK_*` and `THUMBNAIL_BLOCK_*` precede the first `;TYPE:` block.
2. `CONFIG_BLOCK_*` follows the last `;TYPE:` block and is the final
   semicolon-prefixed content in the file.
3. The machine start / end G-code wraps the layer stream but sits *inside*
   the envelope — header/thumbnail come first, config-dump comes last
   (OrcaSlicer parity).

**Thumbnail format:**

- Triggered by `--thumbnail <path>` CLI flag pointing to a PNG file.
- Bytes are validated against the PNG magic header (`\x89PNG\r\n\x1a\n`);
  non-PNG inputs are a fatal error.
- Base64-encoded with 78 characters per line, each line prefixed by `"; "`,
  matching OrcaSlicer's wire format exactly so downstream tools (printer
  UIs, gcode preview viewers) parse it identically.

The block is **OrcaSlicer-parseable**: printer firmware and Orca-family parsers
key off the inner `; <tag> begin <W>x<H> <len>` / `; <tag> end` framing that
canonical `export_thumbnails_to_file` (`OrcaSlicerDocumented/src/libslic3r/GCode/Thumbnails.hpp`)
emits. Per entry:

  ; <tag> begin <W>x<H> <len>
  ; <base64 chunk, ≤ 78 chars per line>
  ; <tag> end

  e.g. (PNG):  ; thumbnail begin 300x300 123456
                ; <base64 ...>
                ; thumbnail end

`<tag>` is one of five values returned by the per-format `tag()` overrides:
  - PNG  → `thumbnail`
  - JPG  → `thumbnail_JPG`
  - QOI  → `thumbnail_QOI`
  - BTT_TFT (Biqu/BIQU RGB565 hex, `;<WWWW><HHHH>\r\n` header, per-row `;` prefix + `\r\n`)  → `thumbnail_BIQU` (Raw body, spliced verbatim)
  - ColPic (QIDI header + RGB565 palette + run-length payload, one line per image: `;gimage:` for the first ColPic entry, `;simage:` for later ones; 512px aspect-preserved cap)  → `thumbnail_QIDI` (Raw body, spliced verbatim)

`<len>` is the total base64 character count for the entry (Base64 bodies only;
Raw bodies have no `<len>` header). Base64 lines are wrapped at 78 characters
(canonical `max_row_length`). ColPic and BTT_TFT payloads are self-framed
and spliced verbatim between the outer sentinels.

The block contains one entry per spec in the `thumbnails` config key
(`"WxH/EXT,WxH/EXT"`, e.g. `"48x48/PNG,300x300/PNG"`), in spec order. When
the key is absent, the block contains a single `thumbnail` entry at the
source PNG's dimensions, with the source bytes passed through un-re-encoded.

**Fork-facing single-source-PNG contract (deviation from fork ticket 011).**
The fork renders ONE high-res top-down PNG and passes it via `--thumbnail`;
requested sizes/formats travel in the `thumbnails` config key; PnP owns
the decode/resize/encode fan-out. See `D-173-THUMBNAIL-SINGLE-PNG` in
`docs/DEVIATION_LOG.md`.

**Configurable header fields (config keys, packet 55):**

| Key | Type | Default | Purpose |
|---|---|---|---|
| `filament_diameter` | f32 (mm) | `1.75` | Header `; filament_diameter` line; consumed by some post-processors. |
| `filament_density` | f32 (g/cm³) | `1.24` | Header `; filament_density` line. |
| `max_z_height` | f32 (mm) | `0.0` (auto) | Hard cap reported in header; `0.0` means "use per-print z_max". |
| `thumbnail_path` | string | `""` | Alternative to the `--thumbnail` CLI flag; CLI wins when both set. |

### Per-role feedrate emission (Normative — Packet 52)

`DefaultGCodeEmitter` carries a `FeedrateConfig` struct (bound at
construction from `ConfigView` at the postpass dispatch site) that
holds all 26 per-role speed keys (mm/s). `resolve_feedrate(role,
speed_factor) -> f32` is invoked at the print-move and z-hop builders
when `Move.f` is `None`; the resulting F-token is computed as
`round(speed_mm_per_s * 60.0 * speed_factor * 1000.0) / 1000.0`
(mm/min, three decimal places). `speed_factor` is clamped to
`[0.05, 5.0]` before multiplication. **The clamp is PnP ADR-0052, not
OrcaSlicer parity**: a delegated read of the canonical checkout found no such
clamp in `GCode::_extrude_piece`, `GCodeWriter::set_speed` or the `GCode/`
extrusion path. The bounded role/factor/clamp/rounding contract is pinned by
`H-GCODE-FEEDRATE` (`docs/testing/properties.md#h-gcode-feedrate`).

First-layer detection: `resolve_feedrate` selects the `initial_layer_*`
override variants (`initial_layer_speed`, `initial_layer_infill_speed`,
`initial_layer_travel_speed`) when the move's layer is layer 0.
First-layer membership is determined by comparing `Move.z` against the
committed `layer_height` with an epsilon tolerance; explicit
`is_first_layer` flags on `GlobalLayer` are not present in the IR
post-Packet 52.
<!-- VERIFY: resolve_feedrate (crates/slicer-gcode/src/emit.rs) does not
     reference the initial_layer_* fields — FeedrateConfig declares them
     (crates/slicer-ir/src/feedrate.rs) but the resolution match never reads
     them, and no first-layer detection (z-compare or flag) exists in the
     function body as of 2026-08-06. The claims above are unverified. -->

### Stream-level extrusion mode (Normative — packet 54, 59)

`GCodeCommand::Move.e` is an absolute E position in the IR (the
E-accumulator); serialization converts consecutive moves into signed
deltas in **relative** extrusion mode (M83) or emits absolute positions in
**absolute** mode (M82). Mode is a stream-level invariant — the emitter
opens the stream with `GCodeCommand::ExtrusionMode { absolute }` (packet
59) and resets the E-accumulator with `G92 E0` on mode change or layer
reset. Mode is selected by the config key `use_relative_e_distances`
(boolean; default `true` → M83). Carrier helper:
`DefaultGCodeSerializer::with_extrusion_mode(mode)`. In **absolute** mode the
serializer must keep the accumulator equal to the last emitted absolute E:
Moves set it, `G92 E<value>` resets it, and Gcode retracts/unretracts emit the
updated absolute position (never a bare delta). The exact text/state contract
in both modes is pinned by `H-GCODE-SERIALIZE`
(`docs/testing/properties.md#h-gcode-serialize`).

### M73 progress emission (Normative — packet 175)

`inject_m73` (`crates/slicer-gcode/src/m73.rs`) runs inside
`DefaultGCodeEmitter::emit_gcode` after the estimator fills
`metadata.estimated_print_time_s`, operating on `GCodeIR.commands` as
`GCodeCommand::Raw` entries so post-process modules and the serializer see the
injected lines. Emission contract:

- The M73 pair is **prepended to the head** of the command list, so it
  precedes the `ExtrusionMode` command (which is no longer index 0 when
  M73 is enabled). `machine-gcode-emit` at `PostPass::GCodePostProcess`
  rebuilds the stream rather than splicing, so the resolved start template
  still precedes both the M73 pair and `ExtrusionMode`; the ordering is
  pinned by `machine_start_gcode_precedes_m73_and_extrusion_mode` in
  `modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs`.
- The emitter injects `M73 P<pct> R<remaining_min>` followed immediately by
  an identical `M73 Q<pct> S<remaining_min>` line (same estimate for both
  masks; OrcaSlicer `M73 P%s R%s` / `M73 Q%s S%s` reference masks) at three
  points: **stream start** (`M73 P0 R<total_min>`), **changed-value layer
  boundaries** (after each `;LAYER_CHANGE` `Raw` marker whose `(pct, min)`
  differs from the last emitted pair — Orca's `process_line_move` dedup; `P`
  values are monotonically non-decreasing), and **stream end**
  (`M73 P100 R0`). Empty/zero-total streams are a no-op.
- Filament-used and estimated-printing-time comments are appended as
  `GCodeCommand::Raw` entries: `; filament used [mm] = …`,
  `; filament used [cm3] = …`, the `; filament used [g] = …` line (only when
  a filament density is configured — never `0.00`), and
  `; estimated printing time (normal mode) = …` (`format_time_dhms`
  formatting, zero-leading units omitted, seconds always present). These
  comment lines are unconditional.
- `disable_m73` (bool, default `false`) suppresses **only** the M73 lines —
  neither the `P`/`R` nor the `Q`/`S` pairs — while the filament/time comment
  block remains present.

### Polyline simplification and precision (Normative — packet 60)

Seven `ResolvedConfig` keys control simplification of polyline geometry
at G-code emit and slice-layer finalization. All units are millimetres
unless stated.

| Key                       | Type | Default        | Consumer                                                          |
|---------------------------|------|----------------|-------------------------------------------------------------------|
| `gcode_resolution`        | f32  | `0.0125 mm`    | Per-role Douglas-Peucker tolerance for wall-family / brim roles.  |
| `infill_resolution`       | f32  | `0.04 mm`      | Per-role tolerance for infill / solid-infill / bridge / top / bottom. |
| `support_resolution`      | f32  | `0.0375 mm`    | Per-role tolerance for support material / interface.              |
| `min_segment_length`      | f32  | `0.05 mm`      | Drop adjacent segments shorter than this after D-P.               |
| `gcode_xy_decimals`       | u32  | `3`            | Decimal places for X / Y / Z token formatting (via `format_xyz`). |
| `perimeter_arc_tolerance` | f32  | `0.0125 mm`    | Clipper2 arc-tolerance for `slicer_core::polygon_ops::offset(...)` — declared and read per-module by `classic-perimeters`. (P108 deleted an earlier stub `arachne-perimeters`; the module of that name today is a real Arachne generator that does not declare this key.) |
| `slice_closing_radius`    | f32  | `0.049 mm`     | Per-layer Clipper2 `inflate(+r) → inflate(-r)` round-trip after `simplify_polygon_points` in `triangle_mesh_slicer`. |

Per-role tolerance dispatch (consumed by `tolerance_for_role` in
`crates/slicer-gcode/src/serialize.rs`):

| `ExtrusionRole`                                                                  | Tolerance source     |
|----------------------------------------------------------------------------------|----------------------|
| `OuterWall`, `InnerWall`, `ThinWall`, `OverhangPerimeter`, `Skirt`, `Brim`, `GapFill`, `RaftInfill` | `gcode_resolution` |
| `SparseInfill`, `TopSolidInfill`, `BottomSolidInfill`, `InternalSolidInfill`, `BridgeInfill`, `Ironing`, `WipeTower`, `PrimeTower` | `infill_resolution`  |
| `SupportMaterial`, `SupportInterface`                                            | `support_resolution` |
| Travel (synthetic — no `ExtrusionRole`), `Custom(_)` (unknown)                   | `0.0` (no D-P)       |

Legacy-equivalent mode is `gcode_resolution = infill_resolution = support_resolution = min_segment_length = 0.0`, `gcode_xy_decimals = 4`, `perimeter_arc_tolerance = 0.0`, `slice_closing_radius = 0.0`. Setting all seven to those values produces byte-identical G-code to the pre-packet-60 output.

The `format_xyz(value: f32, decimals: u32) -> String` helper formats the
X / Y / Z tokens; F (feedrate), E (extrusion), and temperature continue
to use the previous `format_coord` (which is byte-identical to its
pre-packet-60 behavior at `{:.4}`).

---

## IR Versioning Contract

| Change Type              | Version Bump      | Backward Compatible                |
|--------------------------|-------------------|------------------------------------|
| New optional field added | Minor (1.0 → 1.1) | Yes — old modules ignore it        |
| Field renamed            | Major (1.x → 2.0) | No — requires compatibility shim   |
| Field type changed       | Major (1.x → 2.0) | No — requires compatibility shim   |
| Field removed            | Major (1.x → 2.0) | No — requires compatibility shim   |
| New enum variant         | Minor (1.0 → 1.1) | Yes — old modules treat as unknown |

The existing `extensions: BTreeMap<String, ConfigValue>` field on `ResolvedConfig` carries declared host runtime and module keys without fixed fields in the host's schema snapshot. Adding content to that map does not itself add a serialized struct field; declared keys still follow normal registry validation, defaulting, and scope resolution before interning.

### Sub-IR bump classes and manifest-bound scope (Normative — packet `layer-module-preparation_01`)

**Chosen subsystem bump classes, as landed.** Additive, `#[serde(default)]`
ordered chain carriers take MINOR — "New optional field added", old modules
ignore it: `InfillIR` 1.1.0 → 1.2.0 (`InfillRaftRegion.variant_chain`),
`SupportIR` 2.0.0 → 2.1.0 (`SupportEntry.variant_chain`), `SupportPlanIR`
2.2.0 → 2.3.0 (`SupportPlanEntry.variant_chain`). Historically, the now-deleted
`LightningTreeIR` also moved 1.0.0 → 1.1.0 (`LightningTreeEntry.variant_chain`). Source-selection identity/key
widening takes MAJOR — "Field type changed", even where the nominal map field
spelling is unchanged: `SupportGeometryIR` 1.0.0 → 2.0.0
(`SupportGeometryKey` gains the ordered chain, retaining its layered fields
and the `u32::MAX` sentinel) and `SupportAnalysisIR` 1.3.0 → 2.0.0 (the
widened `SupportGeometryKey` geometry maps plus `family_assignments` moving to
the chain-bearing `SupportSourceKey` at one owner). Each affected owner bumped
once from its live constant. Post-program, wayfinder ticket 148 took
`SupportAnalysisIR` 2.0.0 → 2.1.0 as an additive minor
(`print_plane_occupancy`, `#[serde(default)]`, WIT package
`slicer:prepass-support-geometry@2.1.0`).
`CURRENT_SLICE_IR_SCHEMA_VERSION` is unchanged
and so are the global manifest bounds.

**Standalone JSON versus populated-owner postcard coverage.** The committed
coverage lives in `crates/slicer-ir/tests/support_geometry_ir_shape_tdd.rs`:
standalone-JSON tests prove additive carrier omission/defaulting — a legacy
payload without a chain normalizes to an explicit `variant_chain: []`
(`support_key_json_legacy_missing_chain_normalizes_to_explicit_empty`),
serialized explicitly (no `skip_serializing_if`) — and populated composite-key
maps reject the ordinary JSON object-map encoding rather than growing a
stringify/entry-list adapter (`support_composite_map_json_rejects_populated_keys`);
populated actual-new-owner postcard round-trips prove complete populated
composite-key maps preserve full identity and every remaining field
(`support_owner_postcard_populated_maps_preserve_full_identity`; the decoded
value consumes all input). Standalone-JSON defaulting is a self-describing
normalization, NOT positional or binary compatibility with old payloads; no
persisted support-owner input loader or decoder exists, so no old-payload
compatibility adapter is defined.

**Manifest bounds check the global host SliceIR, not sub-IR versions
(normative).** The `[compatibility]` `min-ir-schema` / `max-ir-schema` range
is checked by `validate_ir_versions`
(`crates/slicer-scheduler/src/validation.rs`) against the single global host
SliceIR version carried in `DagValidationRequest::host_ir_schema_version` —
not against any of the individual sub-IR schema versions documented in this
file. An unchanged global `SliceIR` therefore needs no manifest-bound edits
when a sub-IR owner bumps, and these per-subIR bumps imply no per-subIR
compatibility enforcement: the global gate never compares them.

### Reservation Table — perimeter parity roadmap (P102–P112)

| Version | Packet | Rationale |
|---------|--------|-----------|
| 4.1.0 | P102 | (prior) — `SlicedRegion.sparse_infill_area` additive field |
| 4.2.0 | P102 | `WallBoundaryType::MaterialBoundary` widening to `Vec<MaterialBoundarySegment>` (T-013). The old single-`adjacent_tool` wire format is deserialized via `WallBoundaryTypeWire` migration adapter; new code writes `segments`. |
| 4.3.0 | P103 | `ThickPolyline` + `Point2WithWidth` additive types (T-042) |
| 4.4.0 | P105 | `LoopType::GapFill` + `ExtrusionRole::GapFill` additive variants (T-062b) |
| ~~4.5.0~~ | ~~P106~~ | STRUCK — reservation was speculative; P106 shipped `overhang_quartile_polygons` on `SurfaceClassificationIR` (bumped 1.1.0 → 1.2.0, see IR 2 above), not on `SliceIR`. `CURRENT_SLICE_IR_SCHEMA_VERSION` was left unchanged at 4.4.0 by P106. |
| 4.6.0 | P109 | `SlicedRegion.external_contour` field + WIT `external-contour` accessor removed (T-P96-D). Field removal is *major* by default, but this ships as a backward-**compatible** minor bump — a deliberate, documented exception; see the Contract note below. |
| 4.7.0 | P112 | `ExtrusionLine` + `ExtrusionJunction` additive types (T-224) |

Reservations apply only to the perimeter parity roadmap (P102..P112 + P106/P107). Other concurrent packets must coordinate with the active roadmap maintainer before bumping. Multiple bumps within a single packet are not permitted.

> **Contract note (P109) — compatible-removal exception.** The contract table above classifies "Field removed" as *major* by default. The `SlicedRegion.external_contour` removal is a deliberate, documented EXCEPTION shipped as a **minor** (4.6.0) because ALL THREE conditions hold: (1) the field had **no live consumer** (superseded by ADR-0013 Model-A per-color fragmentation; consumption was already removed in P105, D-105-AC22-PARITY-RESHAPE); (2) `SlicedRegion` does not use `deny_unknown_fields`, so **serde ignores the now-absent field** and serialized 4.x fixtures still parse; and (3) **every loaded module declares `max_ir_schema = 5.0.0`**, so a 5.0.0 host would fail the scheduler's `validate_ir_versions` gate (`min_ir_schema ≤ host < max_ir_schema`, `crates/slicer-scheduler/src/validation.rs`) for EVERY module — a major bump would break the entire module ecosystem for a removal that changes no behaviour. The original filing's "additive removal" phrasing was imprecise; the accurate term is a *compatible removal*. A removal that does NOT meet all three conditions (there is a live consumer, the shape is not serde-tolerant, or the target host version crosses any module's `max_ir_schema`) MUST take the major bump and the coordinated `max_ir_schema` widening across all modules.

---

## Committed preparation input projections

The new `slicer_sdk::preparation` DTOs (defined in
`crates/slicer-sdk/src/preparation_input.rs`) project committed inputs:

| Committed source / purpose | DTO inventory |
|----------------------------|---------------|
| Paint and full-key identity | `PreparationPaintValue`, `PreparationVariantChain`, `PreparationRegionKey`, `PreparationPaintStroke`, `PreparationPaintLayer` |
| `LayerPlanIR` | `PreparationLayer`, `PreparationActiveRegion`, `PreparationNonplanarShell` |
| `SliceIR` / `SlicedRegion`, `RegionMapIR` | `PreparationRegion`, `PreparationInputPhase`, `PreparationRegionConfig` |
| `SurfaceClassificationIR` | `PreparationFacetClass`, `PreparationBridgeRegion`, `PreparationOverhangRegion`, `PreparationSurfaceObject`, `PreparationSurfaceLayer` |
| `MeshIR` | `PreparationMeshObject`, `PreparationMeshQuery`, `PreparationMeshQueryResult` |
| `SeamPlanIR` | `PreparationSeam`, `PreparationSeamReason`, `PreparationScoredSeamCandidate` |
| `SupportAnalysisIR` / `SupportGeometryIR` | `PreparationSupportCandidateSource`, `PreparationSupportCandidate`, `PreparationSupportGeometryKey`, `PreparationSupportGeometryEntry`, `PreparationSupportSourceKey`, `PreparationSupportFamilyAssignment`, `PreparationSupportAnalysisBatch`, `PreparationSupportGeometryBatch` |
| `SupportPlanIR` | `PreparationSupportPlanRole`, `PreparationSupportPlanRoleRegion`, `PreparationSupportPlanSkeleton`, `PreparationSupportPlanDeclineReason`, `PreparationSupportPlanEntry`, `PreparationRaftPlan`, `PreparationSupportPlanBatch` |
| Selected source identity | `PreparationTargetSource`, `PreparationSelectedTarget` |

`PreparationRegion.phase = PreparationInputPhase::CommittedPrepass`: these are
**committed inputs**, with no future output coverage and no claim to final Layer
output. Region geometry, classifications, paint, and declared-key-filtered
configs retain their committed meaning rather than predicting later stages.

`PreparationPaintValue { Flag(bool), Scalar(f32), ToolIndex(u32), Custom(String) }`
maps losslessly to and from native `slicer_ir::PaintValue` through exhaustive
bidirectional `From` implementations. Exact UTF-8 (including π and Custom
strings) and finite f32 bit identity (including signed zero) are preserved.
`PreparationVariantChain = Vec<(String, PreparationPaintValue)>` preserves element
order. `PreparationRegionKey { global_layer_index: u32, object_id: String,
region_id: u64, variant_chain }` retains native identity; only the WIT boundary
uses a decimal-string region-id, without leading zeros.
Paint-bearing conversion sites include region variant chains, segment
annotations, config keys, seam keys, selected Model key/members, and mesh facet
values/strokes, and support-plan entry variant chains. Capability WIT uses `preparation-paint-value`,
`preparation-variant-chain`, and `preparation-segment-annotations-*`
(`crates/slicer-schema/wit/deps/layer-preparation/layer-preparation.wit`);
ordinary `paint-value` and prepass `paint-value-view` remain unwidened.

**Paint producer evidence boundary (normative).** `SlicedRegion::sparse_infill_area`
is the committed value, empty until `Layer::Perimeters` commitment per its field
documentation (`crates/slicer-ir/src/slice_ir.rs`). `infill_areas` are committed
inputs, never a claimed final inset. The `segment_paint` paths rebuild regions
with default-rest fields: this transport's tests prove exact preservation of
already-committed typed values across production adapters, not production
paint-output completeness. The lightning-geometry portability gate (row 07)
must resolve its own required geometry evidence. No producer repair is implied
or performed by this projection contract.
