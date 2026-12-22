# Context Glossary

A shared vocabulary for the pinch_n_print modular slicer. Definitions only —
no implementation details. See `docs/` for architecture and contracts.

## Terms

### Paint data
Per-facet annotations a user applies to a mesh: material/tool assignment, fuzzy
skin, support enforcer/blocker, and seam enforcer/blocker. Authored in the
**GUI**, not the CLI. Carried in a 3MF as `paint_*` triangle attributes.

### Region modifier (modifier volume)
A sub-volume overlaid on an object that overrides config for the region it
covers (e.g. a denser-infill box, a negative/cut part, a support
enforcer/blocker zone). Authored in the **GUI**, not the CLI. Carried in a 3MF
as extra objects referenced as components, classified by a sidecar.

### Solid (connected component)
A maximal set of triangles in a mesh that are joined to each other through
shared edges — one physically-disconnected piece of geometry. A single STL/OBJ
file often contains several solids fused into one triangle soup; a STEP file
already separates them.

### Split to objects
Fanning a mesh's distinct solids out into separate addressable objects, so each
can be transformed, configured, painted, or region-modified independently. A
user choice exposed in **both** the GUI and the CLI's convert/import path (which
splits by default). The inverse of merging components into one mesh.

### Paint-ready 3MF
A 3MF the backend CLI emits that carries **geometry only** (vertices +
triangles, one or more objects) and no paint data or region modifiers. It is the
hand-off artifact the GUI opens so a user can add paint and region modifiers
there. The CLI's job ends at producing clean geometry; authoring annotations is
the GUI's responsibility.

### Paint semantic
The typed meaning of a piece of **paint data**: `Material`, `FuzzySkin`,
`SupportEnforcer`, `SupportBlocker`, or `Custom`. Paint data is what the user
applies to a facet; its paint semantic is what that mark means. Overlapping
marks of different semantics resolve by deterministic precedence. A paint
semantic is either a **region-split semantic** or carried as a
**segment annotation**, depending on what consuming modules ask for.

### Region-split semantic
A **paint semantic** that a loaded module asks the host to treat as a
region-splitting axis. When such a semantic appears in **paint data** on a base
region, the slicer materializes one or more **painted variants** of that region,
each with its own resolved configuration. Semantics that are not region-split are
carried as **segment annotations** instead. The set of region-split semantics is
decided per slicer instance, not hard-coded.

### Paint-only module
A module whose work is applicable only on layers containing a matching
**painted variant**. Requesting a **region-split semantic** does not make a
module paint-only; it may also run on unpainted layers.

### Variant chain
The ordered sequence of paint-semantic discriminators that distinguishes a
**painted variant** from its base region. Two regions of the same object and
same base region with different variant chains are distinct regions for module
dispatch and configuration purposes. An empty chain identifies the base region.
The order is canonical: ascending `(region-split priority, semantic name)`, so
built-in `material` (100) precedes `fuzzy_skin` (200) and community semantics
(priority ≥ 1000) layer after; ties at one priority break lexically by semantic
name. RegionMapping, paint composition, selection and exact-chain config lookup
all use that one order and never re-sort it.

### Painted variant
A region distinguished from its base by a non-empty **variant chain**. Each
painted variant carries its own resolved configuration — the base config plus
the layered overlays contributed by each semantic in the chain. Painted variants
of the same base region cover disjoint pieces of that base region's geometry.

### Seam-plan identity
The full **active region** identity, including its **variant chain**, to which
one planned seam belongs. A different painted variant cannot inherit that seam;
without its own matching plan it uses local seam selection as a degraded fallback.

### Segment annotation
Per-contour-segment paint metadata that does NOT drive region-splitting. Carries
continuous quantities, seam enforcer/blocker placement, and any per-point paint
data a consuming module reads point-by-point rather than by region. Distinct
from **paint data on a region-split semantic**, which materializes into a
**painted variant** instead.

### Blackboard
Host-owned shared state computed once before any layer is sliced and then
treated as read-only while layers are processed. Modules read from it during
layer execution but never write back to it there.

### Marshalling boundary
The single place where data crossing between the host's internal
representation (IR) and a module's WIT view is translated, in both directions,
and where guest-emitted output is re-attributed to the source **region** it
came from. It owns both the mechanical type translation and the origin-based
identity reconstruction, so the question "how does a value cross the
host/module seam" has one answer rather than several scattered across dispatch
and host-side code.

### Module tier
The coarse grouping of **stages** by pipeline phase — prepass, layer, postpass,
finalization. A tier is vocabulary: a package-name prefix and an SDK trait grouping.
It groups stages but does not define a shared WIT world; each stage has its own
independently versioned package, and a module belongs to exactly one stage and tier.

### Stage contract
The set of exports a module must satisfy to be loadable. The unit of contract is
the stage's independently versioned WIT package, and a module satisfies exactly one
stage package. A change to one stage's package therefore does not invalidate modules
for the other stages in its tier.

### Stage interface
The unit that collapses that gap: one independently versioned WIT **package** per
**stage**, each holding a single interface, so a module declares only the stage
contract it actually implements and a change to one stage cannot invalidate the
others. The package — not the interface — is the unit, because a version attaches
to a package and an interface cannot carry one; interfaces sharing a package share
its version and so bump together. Distinct from **module tier** — a tier groups
stage interfaces rather than fusing them. Decided in ADR-0045.

### Integrated module
A core module compiled natively into the slicer binary itself. It carries the
same manifest, claims, and configuration surface as any other module and sits
at the lowest module-search priority, so an **external module** with the same
module id always overrides it; only dispatch differs — a native call instead of
a WASM instantiation. Distinct from the host's built-in producers, which occupy
host-only stages and are not modules. Decided in ADR-0056.
_Avoid_: native module, built-in module, embedded module

### External module
A module shipped as a loose `.wasm` component plus `.toml` manifest and
discovered on the module search path — regardless of who authored it. Every
module before ADR-0056 was external, and community/user extension always takes
this form; in an edition without a WASM runtime, external modules are skipped
loudly rather than loaded.
_Avoid_: loose module, user module (when provenance rather than authorship is meant)

### Community module
An **external module** authored by a non-core party and distributed as a git
**submodule** into a **fork** of Pinch 'n Print. A temporary, pre-SDK workflow:
while the SDK is not yet consumable as a dependency, a community module ships in
its own repo, is pinned into a fork, and re-declares the WIT types it needs. A
provenance + distribution term, not a capability term — capability-wise it is
exactly an external module. Community modules are referenced by full id
(`com.<owner>.<name>`; `com.core.` is reserved). Real community modules are
never added to this repository; the committed Dragon Curve module is a labeled
example only.
_Avoid_: user module (when authorship rather than provenance is meant)

### Authored coloring
Per-path tool control granted to a module over the output of a fill role it
holds. Granted only by the intersection of two consents: the module **discloses**
the capability via a `claim:authored-coloring` claim in its manifest, and the
config author lists the fill-role claim (e.g. `claim:sparse-fill`) in the
`fill_authored_coloring` setting (overridable per region). A granted module emits
a per-path `tool-index` (`Some`) on `extrusion-path3d`; the host honors it as an
override of the region-resolved tool. Absent either consent, the host strips any
ungranted `Some` and colors per region as usual.
_Avoid_: self-coloring, module coloring, tiled coloring

### Edition
The identity of a shipped artifact set, naming which core modules are
**integrated** and which ship **external**: Developer (all external — today's
layout), Hybrid (an evidence-driven hot set integrated, the rest external), and
Integrated (every core module integrated). Every edition keeps external-module
loading as the extension mechanism wherever a WASM runtime can ship. Decided in
ADR-0057.
_Avoid_: distribution profile, build flavor, distributable

### Per-region output origin
The explicit identity tag a guest attaches to perimeter and infill output pushes
so the **marshalling boundary** can route each push back to the source **region**.
Set via the WIT `set-current-origin` method (host `explicit_perimeter_origin`
field) or the SDK `begin_region` context method. Takes highest precedence in
the additive `effective_perimeter_origin` chain (explicit → perimeter-region
touch → slice-region touch), so a guest that calls `begin_region` at the top
of its `for region in regions` loop tags every wall loop, infill area, seam
candidate, reordered wall loop, sparse/solid/ironing path with the correct
region — restoring per-tool sparse-infill distribution on multi-region prints.
Distinct from the `touch_slice_region` / `touch_perimeter_region` fallback,
which is defence-in-depth for guests that forget `begin_region` and is the
only origin source for the support stage (deferred to a sequel packet).

### Global layer
One authoritative horizontal slicing plane spanning the whole build and shared
by every object. The canonical Z list against which all per-object layers are
aligned.

### Sublayer
An ordered execution subdivision anchored to a global layer that does not create a model slice at its own Z; the anchor determines when it prints, not the sublayer's permitted physical Z.
_Avoid_: Intermediate layer, non-planar layer

### Print event
One entry in the authoritative physical execution timeline, identified independently of its sorted position and carrying the capabilities available at its print height.
_Avoid_: Layer (when no model slice exists), layer event

### Anchored entity
A printable work item assigned to one global layer for execution ordering while declaring its own planar Z or continuous Z span and applicable pipeline capabilities.
_Avoid_: Global layer, sublayer

### Z-spanning print entity
A continuous printable entity anchored to one global layer whose points cross more than one global-layer height interval and which remains atomic to preserve continuity.
_Avoid_: Sublayer, non-planar layer

### Object-local layer
A layer counted relative to a single object, independent of where that object
sits in the global Z list. Each maps deterministically onto a **global layer**.

### Sync layer
A **global layer** where objects printing at different layer heights line up on
a common Z. Decided during planning, not recomputed while printing.

### Catch-up layer
A layer where an object that has fallen behind the global Z spans from its
previous local height up to the next **sync layer** in a single step.

### Active region
A single object's **region** at one **global layer**, carrying its fully
resolved configuration — no remaining fallbacks or overrides left to apply.

### Region override
A configuration or module-selection change applied at the scope of a **region**,
narrowing or replacing what the object-level config would otherwise specify.
One instance of a **config scope** — the region-level one. (Distinct from
**Region modifier** — see Flagged ambiguities.)

### Config scope
The level at which a setting is stated: the whole print, one object, a **layer
range**, a **region modifier**, a **paint semantic**, or a tool. Scopes are
ordered, and a setting stated at a narrower scope replaces the same setting from
a wider one. What a scope *is* is independent of how a source document spells it.
_Avoid_: Config namespace, config level, override tier

### Scope delta
The set of settings stated at one **config scope** — only those actually
authored there, never a full configuration with unstated values filled in. The
absence of a setting from a scope delta is what distinguishes "not stated here"
from "stated, and equal to the default".
_Avoid_: Config overlay, partial config, config patch

### Config schema registry
The single joined declaration of every config key the running slicer
recognises — those the host declares and those contributed by each loaded
module — carrying each key's type, default, bounds and **scope eligibility**.
Assembled per run, because which keys exist depends on which modules loaded.
_Avoid_: Config schema, key table, config manifest

### Scope eligibility
Which **config scopes** are permitted to state a given key. Permissive by
default: a key is statable at every scope unless its declaration denies
specific ones. A key denied at a scope cannot be stated there at all, rather
than being accepted and ignored.
_Avoid_: Overridable-per-region, allow list, override permission

### Declared extension key
A setting recognised by the **config schema registry** whose resolved value belongs to the extensible portion of a region's configuration rather than its fixed field set. Host-declared and module-declared settings can both have this form, with the same declared type, default, bounds, and scope eligibility.
_Avoid_: Unknown key, unvalidated extra

### Persisted IR schema
The versioned shape of a stored pipeline intermediate representation, distinct from the **stage contract** a module satisfies. New content inside an existing extensible setting collection is not itself a new stored record shape.
_Avoid_: Stage contract (when stored representation is meant), WIT version

### Authored value
What a source document states for a setting, as distinct from the **resolved**
value a module finally reads. The two differ whenever a scope above it restates
the setting, an **automatic value** expands, or ingestion mistypes it — which
makes the authored value an oracle independent of the resolution code.
_Avoid_: Raw value, input value, user value

### Automatic value
A value that stands for "derive this" rather than for itself — OrcaSlicer's
`0` line width meaning "compute from nozzle diameter", or `-1` interface layers
meaning "match the other side". Expanded once during resolution, so no
consuming module ever reads the placeholder at its read point. Rules needing
only config expand at the resolution phase; rules needing stage context
(role, layer state, per-move geometry) expand at the stage that owns that
context.
_Avoid_: Sentinel, magic value, zero-means-auto

### Layer range
A Z span of a single object over which settings are stated, and a **config
scope** in its own right. Distinct from a **region modifier**, which selects the
space it covers by geometry rather than by height, and from a **global layer**,
which is a slicing plane rather than a span.
_Avoid_: Height range, layer-height modifier, Z range

### Modifier kind
What a **region modifier** does to the geometry it covers: restate settings over
it, cut it away, or mark it as requiring or forbidding support. A property of the
modifier itself, not of the settings it happens to carry.
_Avoid_: Part subtype, modifier type, modifier scope

### Claim
An exclusive capability slot (e.g. generating infill) that exactly one module
holds for a given layer/object/region. Prevents two modules from contending for
the same job.

### Support family
A matched support strategy planner and support layer renderer that together implement one support mechanism and are selected as a unit.
_Avoid_: Support generator (when referring to only one half of the family)

### Support candidate
A host-identified unsupported or explicitly enforced surface region that an assigned support family evaluates for support contact.
_Avoid_: Support body, support volume

### Support demand
A support candidate accepted by its assigned support family as requiring contact from a support body.
_Avoid_: Required support body, support candidate

### Feasible support envelope
The per-layer baseline space within which a support strategy may consider placing material after shared hard constraints are applied; a strategy must tighten it for its own geometry and clearance rules.
_Avoid_: Support body, collision polygons

### Support body
A connected structural region selected by a support strategy to carry one or more support demands toward eligible termination surfaces.
_Avoid_: Feasible support envelope, support demand

### Support routing cell
A host-assigned portion of feasible support space that one support family may use to route bodies for an attributed demand group.
_Avoid_: Model region, support body

### Support strategy planner
The cross-layer half of a support family that converts shared support analysis into immutable per-layer strategy geometry before layer execution begins.
_Avoid_: Support generator, support filler

### Support layer renderer
The layer-independent half of a support family that converts its strategy geometry into printable support paths for one layer.
_Avoid_: Support planner, support generator

### Layer preparation
A layer module's whole-print planning capability, used to prepare information
for its own later layer processing.

### Prepared layer plan
Immutable information produced by a layer module's **layer preparation** and
consumed privately by that same module. Its meaning and format belong to the
owning module.

### Prepared plan piece
A named portion of a **prepared layer plan**. The owning module defines the
piece's meaning and how it relates to the rest of its plan.

### Preparation phase
The four host-owned phases of a prepared-plan owner (`Unready`, `Staging`,
`Ready`, `Disposed`), typed as `PreparationPhase`. Readiness is the `Ready`
phase rather than a separate flag, so a metadata snapshot can never report a
phase and a readiness that disagree.

### Prepared plan projection
Diagnostic geometry supplied by the owner of a **prepared layer plan** for
visual inspection of that plan alongside other pipeline stages.

### Degraded success
A slice that finishes despite one or more non-fatal module failures. The result
is usable but flagged as degraded, and every failure is reported — never silent.

### Fatal failure
A module, contract, or integrity error that aborts the slice immediately. No
silent continuation past the failure.

### Shell depth
Depth, in layers, of a region within its owning object's top or bottom shell zone. `0` = exposed surface; `None` = outside any shell zone of that object. A property of a region of an object, computed per-object — not shared across objects on a layer.

### Infill
The sparse or solid extrusion paths filling the interior of a region's
wall-inset polygon. Produced by `Layer::Infill` modules (raw segments) and
connected by the `Layer::InfillPostProcess` linker (see Infill linker). Divided
into five roles — sparse, top-solid, bottom-solid, internal-solid, bridge — each
carried by a pre-partitioned polygon (`sparse_infill_area`, `top_solid_fill`,
`bottom_solid_fill`, `internal_solid_fill`, `bridge_areas`) produced by the host
at `Layer::Perimeters` commit with precedence
`bridge > bottom > top > internal > sparse`.
Under the order-lock exception (ADR-0063), order-locked paths are self-clipping
and may occupy neighboring fill domains; the linker differences untagged fill
of the same region by their swept footprint.

### Fill holder
The module currently configured to produce extrusions for one of the five
infill roles on a region (the internal-solid role rides the top-fill holder).
Selected per-role via `top_fill_holder` /
`bottom_fill_holder` / `bridge_fill_holder` / `sparse_fill_holder` (default
`"rectilinear-infill"`). Distinct from a **declared claim**: a module may
declare a claim it never holds (out-prioritized by another holder), and may
contain emission code for a role it neither declares nor holds (dead until the
manifest adds the claim). The `should_emit(role)` gate keys on the *held* set,
not the *declared* set.

### Declared claim vs held claim
A **declared claim** is a capability slot a module's manifest says it *can*
hold. A **held claim** is what the host dispatcher resolves that module to
actually hold for a given `(layer, object, region)` triple at runtime. Code
branching on `should_emit(role)` is gated by the *held* set, so a module
emitting code for a role it doesn't declare is dead code, not a user option —
until the manifest adds the claim and the user configures the module as the
holder.

### Infill linker
The single `Layer::InfillPostProcess` module that connects raw infill segments
(emitted by all `Layer::Infill` modules) into continuous multi-point polylines,
uniformly across all regions and modules, applying the infill overlap offset
and re-clipping against the partitioned fill polygons. Linking is per
(region, role); endpoint connection *between* regions happens only inside a
wall-sharing group — never across perimeter walls. Required infrastructure —
without it, infill is raw disjoint segments with maximum travel. Distinct from
`Layer::PathOptimization`, which sorts already-linked whole entities but does
not connect endpoints. Diverges from OrcaSlicer, which links inside each fill
class. See ADR-0025 (+ 2026-07-01 amendment).

### Anchor band
The strip of supported material beside a bridge area that wave bridge fill deliberately extrudes into so its first fronts bond to solid ground. Owned by the emitting fill holder under the order-lock exception; never a partition polygon of its own.
_Avoid_: Anchor area, seed zone, bridge margin.

### Order lock
A per-path marker grouping extrusion paths whose print order and direction are physically loadable. Locked paths form an atomic contiguous sequence: stages that reorder, reverse, merge, clip, or trim infill must leave locked blocks untouched, ordinary fill must not overlap a locked path's swept area, and G-code emission preserves every authored point. Host-enforced at mutation points. Not a role and not tied to any one module — any fill holder may lock its output.
_Avoid_: sequence tag, no-sort, pinned path, chain id.

### Wall-sharing group
A base region together with the wall-less sibling regions that share its
perimeter walls: paint virtual-variants without their own perimeter entry, and
modifier sub-regions (see Modifier sub-region). Boundaries *within* the group
carry no walls, so infill may anchor or connect along them; boundaries between
groups are wall-backed and infill never crosses them. The only scope in which
the infill linker connects paths across region boundaries. See ADR-0025
amendment and ADR-0030.

### Modifier sub-region
A wall-less sub-region produced by intersecting a modifier volume's
cross-section with its base region's fill areas: it has its own region
identity and config (e.g. a different infill density) but shares the base
region's walls — no perimeters are generated at the modifier boundary.
Contrast with paint splits, which produce fully walled regions. The mechanism
behind local-stiffness infill modifiers. The sub-region carries an empty `variant_chain`; its identity is its modifier-namespace `region_id` (base × 1 000 003 + modifier_hash), with `wall_source_region_id` pointing back to the base region. See ADR-0030.

### Lightning tree
The branching structure that lightning infill extrudes: grown top-down across
all layers of an object (each layer's branches must land on the layer below),
then sampled per layer at fill time. Tree generation is a whole-object,
cross-layer computation (a PrePass concern), not a per-layer one; the
lightning module only samples the finished trees for its layer and emits raw
branch polylines. See ADR-0029.

### Infill overlap
The lateral inset applied to infill scan lines so they overlap the perimeter
walls, ensuring adhesion and avoiding gaps at the wall/infill boundary. In
PnP, applied by the infill linker module (not the infill module or the host
partition) as a Clipper2 offset on the wall-inset polygon before re-clipping
raw segments. OrcaSlicer applies it inside the fill class. PnP centralizes it
in the linker so infill modules emit geometry only.

### Bridge anchor
The already-printable geometry beneath or beside a potential span — lower-layer
material or perimeter walls — that bridge extrusion can attach its ends to. An
area with no anchor on any side is not bridged; it is unsupported overhang for
the support system. Distinct from a **support demand**, which asks for new
material underneath rather than a spanning pass above.

_Avoid_: anchor polygon (implementation shape), landing zone

### Floating edge
The portion of a prospective bridge's boundary that has no **bridge anchor**
beneath it — the edge would be laid in air. A prospective bridge fully enclosed
by anchors has no floating edges; one hanging off a cliff face is all floating
edge. Floating edges are the input signal for choosing the direction bridge
lines should run.

_Avoid_: unsupported boundary, open edge

### External bridge
A bridge printed over empty air beneath it — the classic two-anchor span across
a void between lower-layer islands. Decided during surface classification of
the current layer against lower-layer material.

_Avoid_: bottom bridge (role naming), air bridge

### Internal bridge
A bridge printed inside the model volume over sparse infill instead of solid
lower material — the first solid shell above a sparse-infill region promoted to
spanning passes so it does not inherit the sparse pattern. Decided after sparse
infill geometry exists, not during surface classification; carries its own
flow/speed settings distinct from **external bridge** ones.

_Avoid_: bridge-over-infill (mechanism name), shell bridge

### Overhang quartile
The discrete severity band (1 = least severe, 4 = most severe) classifying
how far a wall vertex sits from the nearest supported edge on the layer
below, measured in multiples of line width. Absent (`None`) means the vertex
is fully supported — quartile 0 is not a valid state.
_Avoid_: overhang band, overhang level

### Curled height
The estimated vertical distance (mm) a wall segment has lifted away from the
layer below during printing, computed once per segment by comparing the
current layer's outer wall to the previous layer's boundary and curvature.
`None` where no previous layer exists (layer 0) or no curling was detected.
_Avoid_: curl amount, warp height

### Artificial curl distance
A synthesized "distance from support" value derived from a nearby segment's
**curled height** and proximity, expressed in the same units as overhang
distance so it can be classified through the same **overhang quartile**
bands and slowed via the same overhang speed configuration. Lets
curl-avoidance reuse the overhang speed table on the layer above a curled
segment, instead of a separate curl-specific one.
_Avoid_: curl distance, synthetic distance

### Central/spine edge
An edge of the Arachne skeletal-trapezoidation graph classified as lying on
the medial axis of the input polygon — the locus a variable-width toolpath
walks along, as opposed to a **rib edge**, which runs perpendicular out to
the polygon boundary. Marked by the faithful `dR < dD * sin(transitioning_angle/2)`
predicate; the sequence of central edges within one topological domain is
what `connectJunctions` stitches into a single toolpath.

### Region order
The Arachne ordering pass over finalized extrusion lines, before they become
`WallLoop`s. It applies OrcaSlicer's odd-after-enclosing constraint so an
inner region follows its enclosing outer region. It uses spatial adjacency
constraints and a deterministic topological walk, with the selected wall
sequence governing direction. It establishes a proposed region order; the
perimeter module owns committing that proposal as the final `WallLoop` print
order.

### Region-order constraint set
The directed before/after relation between spatially adjacent Arachne
extrusion lines. A valid region-order constraint set is acyclic because it
contains only canonical adjacent-inset relations; cycle recovery is not part
of region ordering.

### Committed wall sequence
The final print order for walls governed by `wall_sequence`, established by
the perimeter module. Path optimization may reduce travel within this order,
but must not invert the selected wall sequence.

### Wall sequence
The configured three-state ordering policy for a region's walls: `InnerOuter`,
`OuterInner`, or `InnerOuterInner`. It is resolved by the perimeter module and
preserved across execution boundaries; it is not reducible to an outer-first
boolean.

### Role partition
The division of a region's fillable area into the four canonical
**extrusion-role** polygons — sparse infill, top solid fill, bottom solid
fill, and bridge — each of which is a distinct fill job with its own pattern,
density, and boundary. Canonical OrcaSlicer establishes it by bucketing
surfaces on `extrusion_role` in `group_fills` and keeps the buckets disjoint
by mutual clipping. A role partition is not a single area: the union of the
four polygons is a strictly weaker object, and substituting the union for the
partition is what lets one role's extrusion cross another's territory.

### Cross-region link
A join between two infill polylines that belong to sibling regions of the same
role, rather than to one region. It is a deliberate Pinch 'n Print improvement
over canonical, which links only within a single fill surface, and it is what
lets a region split — by paint, by **region modifier**, or by variant — stop
costing a travel move at every seam. It is constrained by the **role
partition**: siblings are joined per role, never across roles.

### SparsePointGrid
A sparse spatial-hash utility used by Arachne region ordering to find nearby
extrusion junctions without allocating a dense grid. Its cell size is the
search radius itself; queries return candidates from cells intersecting the
query area. The caller owns the precise eligibility predicate.

### Rib edge
An `EdgeType::EXTRA_VD` perpendicular-foot edge pair inserted after every
transferred spine edge during Arachne graph construction, connecting a
spine node to the polygon boundary. Ubiquitous — inserted at every
transferred edge, not just at reflex corners — and unconditionally
non-central; it delimits one side of a **quad**, but is never itself
walked by `connectJunctions`.

### Quad (Arachne)
The unit cell of the Arachne skeletal-trapezoidation graph: a
four-sided region bounded by two **central/spine edges** and two
**rib edges**, produced per-cell during graph construction from the
underlying Voronoi diagram. Centrality, bead-count assignment, and
propagation all operate over the quad/rib topology rather than raw
Voronoi cells.

### Edge junctions
The OrcaSlicer-faithful per-edge extrusion storage: one `Vec<ExtrusionJunction>`
per edge (matching OrcaSlicer's `LineJunctions` typedef), ordered peak-side
(high R) to boundary-side (low R), with `perimeter_index == junction_idx`.
`connectJunctions` walks each domain as a single chain and emits these vectors;
`stitch_extrusions` reconnects the fragments into closed perimeters.

### Domain-start
A central edge with no predecessor in its topological domain (the
`!prev`-equivalent condition) — the point from which `connectJunctions`'s
quad-chain walk begins for that domain, mirroring OrcaSlicer's
`unprocessed_quad_starts` bookkeeping.

### `getNextUnconnected`
The traversal step `connectJunctions` uses to advance from one central
edge to the next unprocessed edge in the same domain, via a
`next`-then-`twin`-hop continuation. Requires the graph's `next`/`prev`/
`twin` pointers to be topologically faithful to the domain structure
(not copied verbatim from the raw per-cell Voronoi DCEL) for the walk to
terminate correctly and cover every edge exactly once.

### `BeadingPropagation`
The recursive traversal that assigns bead counts to every **quad** in a
topological domain, starting from the widest edge and propagating inward
via the quad/rib topology. Each step consults the `BeadingStrategy` stack
to determine how many beads fit at the current edge's radius, then
records the count and continues to the next narrower edge. The result is
a per-edge bead count that varies smoothly along the domain, enabling
variable-width extrusion.

### `getBeading`
The `BeadingStrategy` method that computes the bead layout (count,
positions, widths) for a given edge radius. Called by `BeadingPropagation`
at each step; returns a `Beading` containing the ordered list of bead
widths and their offsets from the medial axis. The strategy stack
composes multiple strategies (e.g. widening, narrowing, middle-out)
via delegation.

### Wall line width (vs. bead width vs. flow spacing)

Three width-like quantities that are NOT interchangeable — conflating them
caused both the tiny-polygon unit issue and the two wall-width bugs, so keep the
domains straight:

- **Wall line width** — the user-facing extrusion width in mm
  (`outer_wall_line_width` / `inner_wall_line_width`). What the printed bead
  physically measures across. This is the number the user configures and the
  number G-code flow math must reproduce.
- **Flow spacing** — the centre-to-centre distance between adjacent
  extrusions: `spacing = width − layer_height·(1 − π/4)` (canonical
  `Flow::rounded_rectangle_extrusion_spacing`; PnP
  `slicer_core::flow::line_width_to_spacing`). Always strictly narrower than
  the width, because adjacent rounded-rectangle beads overlap at their
  semicircular flanks.
- **Bead width** — Arachne's per-junction target width inside the beading
  engine. **Arachne bead widths ARE flow-spacing values**, not extrusion
  widths: canonical feeds `WallToolPaths` `bead_width_0/x =
  ext_perimeter/perimeter_flow.scaled_spacing()`, and everything the
  `BeadingStrategy` stack computes and stores on junctions lives in that
  spacing domain. At emission, canonical converts BACK to an extrusion width
  (`VariableWidth.cpp::thick_polyline_to_multi_path`:
  `flow.with_width(unscale(w) + height·(1 − π/4))`); PnP does the same in
  `arachne-perimeters::build_walls` via `flow_to_width`.

Rules of thumb: config keys and `PerimeterIR` vertex widths are WIDTHS;
everything between `arachne_params_from_config`'s `line_width_to_spacing` and
`build_walls`' `flow_to_width` is SPACING. A width smuggled into the spacing
domain under-extrudes by `layer_height·(1 − π/4)` (~10.7% at 0.4/0.2) —
exactly D-160 Bug B. `classic-perimeters` never enters the spacing domain, so
it has no back-conversion; that asymmetry is intentional.

A non-positive flow spacing (width ≤ layer_height·(1 − π/4)) is a **config
error, not a value**: canonical throws `FlowErrorNegativeSpacing` and the
slice aborts; PnP returns an error that every caller must treat as
slice-fatal (D-162). There is no "no usable spacing" sentinel and no
fall-back-to-width — a surviving sentinel is how a width re-enters the
spacing domain.

### Transition end
The narrow end of a **quad** where the bead count decreases by one
relative to the wide end — the point where a variable-width extrusion
transitions from N beads to N-1 beads. Marked by the `BeadingStrategy`
when the edge radius can no longer accommodate the current bead count.
The transition's geometry (length, position along the quad) determines
the smoothness of the width change in the printed toolpath.

### `filterNoncentralRegions`
The post-processing step that discards **quad** regions whose central
edge is classified as non-central (i.e. `dR >= dD * sin(θ/2)`), so that
only truly medial-axis-aligned regions survive to bead-count assignment.
Prevents the variable-width walk from following edges that are too close
to the polygon boundary, which would produce degenerate or zero-width
extrusion.

### Local maximum
A **central edge** whose radius is greater than both its predecessor and
successor in the domain — a local widening of the polygon. The
`BeadingStrategy` stack uses local maxima as the starting points for
bead-count propagation (widest-first), ensuring the bead count is
assigned at the most generous cross-section and then reduced as the
domain narrows.

### `separateOutInnerContour`
The graph-construction step that isolates the inner (hole) contour's
Voronoi cells from the outer contour's, producing a separate
skeletal-trapezoidation graph for each topological contour. Without
this, the medial axis of a hole would be walked as if it were part of
the outer boundary, producing toolpaths that cross the void. Each
contour's graph is then processed independently through bead-count
assignment and `connectJunctions`.

### Fixed-inset wall model
The OrcaSlicer wall-placement model that the D-105 beading fix implements: the
beading strategy places capped walls at uniform `optimal_width` insets (one Flow
spacing) with the surplus region thickness carried as `left_over` (infill),
rather than distributing the cap's beads across the full polygon thickness. In
PnP this is realized by `LimitedBeadingStrategy::compute` recomputing the parent
at `optimal_thickness = max_bead_count * optimal_width`. The contrast is the
pre-D-105 buggy behavior of `DistributedBeadingStrategy`, which distributes
`max_bead_count` beads across the full region thickness, producing variable bead
widths in different insets. The PnP cap of `optimal_bead_count` at
`max_bead_count + 1` is the signal that triggers the fixed-inset model; the
under-cap boundary (`bead_count == max_bead_count && even`) is the boundary case
where a center sentinel marks where infill/skin should align.
_Avoid_: distributed wall model, thickness-distributed beading

### Discretize cases (Arachne)
The three-case analysis of OrcaSlicer's `SkeletalTrapezoidation::discretize`,
which determines which Voronoi edges get subdivided and how: (1) seg-seg or
secondary → `{start, end}` with no subdivision; (2) point-segment → parabolic
discretization; (3) point-point → a straight edge subdivided by
`discretization_step_size` with angular marking vertices. A faithful port must
distinguish all three. The PnP port's `discretize_edge` currently collapses
cases 1 and 3 into one `!is_curved` branch — a latent divergence tracked by
spec packet 154 (thin-strip collapse). The PnP `is_curved` flag (from boost
voronoi) corresponds to case 2; `!is_curved` covers both case 1 and case 3.

### split-middle threshold
A `BeadingStrategy` parameter (OrcaSlicer `wall_split_middle_threshold`, PnP `get_split_middle_threshold`) that sets the thickness at which the middle bead of an odd-bead-count region is split into two, distinguishing the "split" parity branch from the "add" branch in `DistributedBeadingStrategy::optimal_bead_count` and `RedistributeBeadingStrategy`'s transition-thickness math. In PnP it is a required trait method forwarded by all four decorators to the innermost `DistributedBeadingStrategy`. See also **intersection-distance gate** and **Fixed-inset wall model**; recorded as a parity residual in `docs/DEVIATION_LOG.md` D-155.

### intersection-distance gate
The `dist_greater` predicate in `ExtrusionLine::simplify` (`Arachne/utils/ExtrusionLine.cpp:163-175`) that rejects removing a junction when the intersection of the extended `(prev_prev, prev)` and `(curr, next)` lines lies farther than `smallest_line_segment_squared` from either `prev` or `curr`, even when the segment-length and height-2 tests would otherwise allow removal — guarding against artifact "spikes" on near-colinear polylines. Ported into PnP's `simplify_distance_gated` tier-3 special case (packet 155, G20). See also **Split-middle threshold**; the G20 RED test's parameters were corrected under `docs/DEVIATION_LOG.md` D-156.

### Self-captured baseline
A regression fixture recorded from PnP's own prior output, not from an
independent OrcaSlicer reference. Green means "unchanged from the snapshot,"
never "correct"; a **structural invariant** that never existed cannot be
proven by a self-captured baseline alone. See ADR-0042.

What is unavailable is an OrcaSlicer *binary* — nothing in this build
environment can be run to produce reference output for a given input, which is
why these fixtures exist at all (see `docs/DEVIATION_LOG.md` D-109/D-112). That
is narrower than "no OrcaSlicer reference exists". OrcaSlicer's C++ *source* is
readable, and a developer who has a checkout can adjudicate canonical behaviour
from it — several entries in `docs/DEVIATION_LOG.md` were settled that way. Any
such checkout is local and gitignored, never vendored, so it is not available to
every developer and must be cited by file and function name, never by line
number (see `CLAUDE.md` §"OrcaSlicer Citation Style"). Reading the source
settles what canonical *does*; it does not produce the numbers a golden needs.

### Structural invariant
A unit-independent assertion of an Arachne correctness property — e.g.
closure within tolerance, loop count/nesting, bead-count sequence,
transitions-present, no self-intersection, coverage ratio, or "no bead wider
than ~2× optimal width" — rather than an equality check against a captured
snapshot or an absolute-coordinate fixture. Invariant to PnP's 1-unit=100nm
divergence from OrcaSlicer (`docs/08_coordinate_system.md`), so it stays
meaningful even where absolute-coordinate comparison would be
flaky-by-construction. See ADR-0042.

### Coverage subject
A source geometry that supplies reproducible Arachne perimeter input and paired
Classic/Arachne output at aligned Z planes. Only coverage subjects contribute to
the observed coverage minimum; the source geometry and both generator
configurations must remain available for reproduction.

### Repeatability margin
The maximum same-subject/same-Z repeated-run delta, capped at `0.02`. It absorbs
measurement instability, not fixture spread or known regressions.

### LLM-visual oracle
The uncommitted OrcaSlicer reference gcode (`tmp/orcaSlicer_arachne_benchy.gcode`),
rendered alongside PnP's own output via `pnp_cli visual-debug` and compared by
the agent's multimodal vision. It **steers** investigation — flagging where two
renders differ — but never **adjudicates** whether a flagged difference is a
real defect; the mechanism must always be confirmed structurally (gcode/IR),
never concluded from the image alone. See ADR-0042.

### Benchy error class
A distinct defect family observed on the benchy reference print (e.g. D4's
inner-wall over-extrusion, D5's dropped bow geometry), used to scope a
**synthetic reproduction fixture** so the fixture reproduces a real,
previously-observed failure mode rather than an arbitrary shape. See
`docs/specs/arachne-parity-recovery.md`.

### Synthetic reproduction fixture
A minimal, hand-built input constructed to reproduce one **benchy error
class** in a fast unit test, backing a **structural invariant** assertion.
Manufactured deliberately rather than sampled from benchy directly, because
simple/arbitrary fixtures do not reliably trigger the error class they are
meant to guard against. See `docs/specs/arachne-parity-recovery.md`.

### Threaded guest
A prepass or postpass module component built with shared memory and atomics that
spawns its own internal worker threads, divides work over immutable input
snapshots, and returns one deterministically merged result to the host. Distinct
from host-side layer fan-out, where the host runs many single-threaded guest
instances in parallel across layers: a threaded guest is one host call that
parallelizes *inside* the module, so the scheduler's serialized stage ordering is
unchanged. Opt-in per module; the default guest target stays single-threaded.

**Not currently constructible — do not design against this term.** Rust cannot
emit a component that spawns a thread on the target this project's guests use.
The engine half is ready (wasmtime accepts shared memory in a component under the
existing configuration); the guest build pipeline is the blocker. See ADR-0049.

### Parallel-safe host service
A host service a **threaded guest**'s worker threads may call concurrently,
having been audited for concurrent re-entry. Ordinary host services are not
parallel-safe: a guest reaching the host re-enters through the module instance's
single execution context, which the runtime serializes. A service being a pure
function of its arguments is necessary but not sufficient — the property is about
the call path, not just the computation.

**Blocked with **threaded guest**, and possibly unreachable.** A component call
takes an exclusive borrow of the store, so several guest threads being inside
host imports at once may not be expressible at all. Do not confuse this with a
*batched* host service, which takes a whole batch in one call from a
single-threaded guest and fans out in native code — that requires only a
thread-safe algorithm, not a concurrent-safe call path. See ADR-0049.

### Deterministic merge
The guest-side reduction that makes a **threaded guest**'s output invariant to
worker count and scheduling order — results are combined by a stable key or
order rather than by completion order. The correctness contract that lets guest
parallelism coexist with byte-comparison baselines: without it, a threaded module
produces run-to-run variation indistinguishable from a regression.

### Lock convergence
The property that all guest lockfiles resolve the same version of any shared
crate within a semver-compatibility line. Divergence is reported by
`cargo xtask build-guests --check` as staleness (exit `1`), one deterministic
line per diverging crate, and is repaired by `--sync-locks`. Semver-major
coexistence inside one lock is not divergence.

## Flagged ambiguities

### "region"
Ambiguous on its own — always qualify which sense is meant:
- **Region modifier** — a GUI-authored sub-volume that overrides config over the
  space of geometry it covers.
- **Active region** / **Region override** — a resolved configuration partition of
  one object at one layer, identified by `(object, base region, variant chain)`.
  Multiple **painted variants** of the same base region count as distinct active
  regions when their variant chains differ.
- **Base region** — the unpainted root partition for an object at a layer, before
  any painted variants are materialized. A base region is the `(object, region)`
  pair you'd identify in an OrcaSlicer print where no MMU paint exists.

### "paint applies to region X"
Ambiguous between two mechanisms — qualify which:
- **Region-split** — the paint causes a **painted variant** of the base region
  to materialize, with its own resolved configuration. Use for discrete paint
  data that should drive per-region config differentiation (e.g. Material extruder,
  FuzzySkin on/off).
- **Segment annotation** — the paint is carried per contour point of the base
  region's contour, with no region-split. Use for continuous quantities and
  per-segment metadata (e.g. seam placement, scalar coefficients).

### Visual-debug tap
A request-gated, read-only capture point at a scheduler stage's committed
output, used by `pnp_cli visual-debug` to produce per-stage/per-layer PNG
evidence. A tap never adds a module, WIT, or **Blackboard** API and never
changes slice geometry — it reads IR the pipeline already committed.

### Tap class
Which capture mechanism a **visual-debug tap** uses, determined by where its
source IR lives (ADR-0040). Three classes: **Blackboard-read** (source is a
whole-print **Blackboard slot** committed during prepass; captured post-prepass
with no per-layer work), **arena** (source is an `apply` commit into a per-layer
`LayerArena` slot; per-layer closure truncatable at the furthest tap), and
**PostPass-whole-print** (source is post-finalization `Vec<LayerCollectionIR>`
or emitted `GCodeIR`; requires running the full pipeline prefix). A request's
furthest selected tap fixes the class, and therefore the cost, of the run.

### Dependency closure (visual-debug)
The minimal set of pipeline work executed to reach a request's furthest selected
**tap**, then stop. For Blackboard-read taps it is prepass through the committing
stage; for arena taps, prepass plus the per-layer stage sequence truncated at the
tap over only selected layers; for PostPass taps it is the whole-print prefix
(all layers → finalization → postpass). Every executed-but-unrendered expansion
and its reason is recorded in the bundle manifest.

### Blackboard slot
One write-once field of the **Blackboard** holding a whole-print IR product
(`SurfaceClassificationIR`, `LayerPlanIR`, `SeamPlanIR`, `SupportGeometryIR`/
`SupportPlanIR`, `SliceIR`, `RegionMapIR`), committed during prepass and read via
its accessor. The committed slot accessor is the read boundary a Blackboard-read
**tap** captures from — an owned clone of the slot payload, never a live borrow.

### Overlay (visual-debug)
A toggleable class of machine events (`travel`, `seams`, `retractions`,
`z_hops`, `tool_changes`) rendered by `pnp_cli visual-debug` as its own
isolated image — faint gray base geometry plus only that class's glyphs —
never composited with other overlays.
_Avoid_: marker layer, annotation layer

### Glyph (visual-debug)
The fixed shape encoding one overlay event kind in a rendered image (seam =
circle, retraction = down-triangle, unretraction = up-triangle, z-hop =
diamond, tool change = square, travel = dotted polyline with endpoint marks).
Shape is the primary distinguisher — a glyph must be identifiable without
relying on color.

### Overlay event
The structured JSON mirror of one rendered glyph, recorded on the image's
manifest entry (`overlay_events`): position in mm plus the event's numeric
payload (retraction length, z-hop height, tool indices, travel polyline and
total length). The manifest mirror and the drawn glyphs come from one
collection pass, so image and data cannot disagree. The events are the
LLM-primary channel; the PNG is confirmation.

### Tool map
A geometry visualization colored by resolved tool index (`color_by: "tool"`)
instead of extrusion role. Colors come from a fixed high-contrast per-index
palette by default, or from the config's authored filament colors
(`tool_color_source: "filament"`) — never inferred.

### Region-key join
Matching `RegionMapIR.entries` (keyed by `RegionKey { global_layer_index,
object_id, region_id, variant_chain }`) to the `SliceIR` region carrying the same
four identifiers, so RegionMapping can be rendered as real region geometry tinted
by its `RegionPlan` dispatch/config instead of a fabricated diagram (ADR-0037
Amendment, packet 161).

### Carrier
A field or side table added to an IR so per-point or per-entity data can travel
between pipeline stages — e.g. a per-point overhang distance or speed factor
stamped by a producer stage and consumed by a later one. A packet may ship a
carrier alone (no live producer or consumer yet) to unblock later packets;
until a producer commits values, a carrier changes no output.

### Slicer-only linker
The production module host's linker, which resolves slicer WIT interfaces only
and no WASI interfaces. A deliberate sandbox: guests cannot touch the machine
(no filesystem, env, args, or network). Packet 225 preserves this property;
ADR-0060 extends it into the accommodating host.

### Accommodating host
A module host extended with WASI preview2 (wasmtime-wasi) so foreign-language
guests whose toolchains always link WASI (Go, C++, WASI-SDK-linked guests) can
instantiate. Capabilities stay default-deny — no preopens, env, args, or
network — so the sandbox's substance survives the extension. Decided in
ADR-0060.

### Production-fit
A feasibility-gate criterion: a candidate component is loadable-and-correct in
the slicer-only linker as-is, with zero host changes. Packet 225's probe
records measure this; it is evidence about the host's constraints as much as
about the languages.

### Language-feasibility
The feasibility gate's actual criterion: whether a language can produce a
working component at all, given an accommodating host. Measured by the
follow-up packet to ADR-0060, which re-runs the candidates with WASI present.

### Foreign-language guest
A guest component authored in a language other than Rust via its own WIT
bindings generator (MoonBit, AssemblyScript, C++, Go). Distinct from the
module-provenance terms (external, community, integrated) — this is the
authoring-language dimension, not where the module ships from.

### Artifact-verified freshness
The property that a guest artifact's embedded WIT world matches the canonical WIT for its stage, established by decoding the artifact (`wasm-tools component wit`) and comparing declarations package-qualified, rather than by fingerprinting WIT input files. The fingerprint covers code inputs only; WIT staleness is answered by the artifact itself.

### Test-quality gate
The `cargo xtask check-test-quality` static check over test code, companion to
the struct-literal gate in `docs/21_data_defaults_and_fixtures.md`. It flags the
mechanically detectable false-green patterns (R1–R8 in
`docs/22_test_quality.md`); a legitimate pattern is exempted by an inline
`// test-quality: <reason>` waiver, which itself documents why the pattern is
correct. Enforce mode since the remediation program's final wave (ADR-0065);
`--report` lists findings without failing.

### Earn-their-keep review
The retirement standard of ADR-0064: a test survives only if a reviewer can
name the specific regression input that would slip through if it were deleted.
Applied by the test-quality remediation program to every audited test;
retire-if-unjustified, with compile witnesses and protected parity evidence as
the two carve-outs.

### Shared guest target
The single cargo target directory `<ws_root>/target/guests` (real layout
`target/guests/wasm32-unknown-unknown/release/`) into which every guest of both
trees builds, replacing the retired per-tree directory under
`crates/slicer-wasm-host/test-guests/`. Guests keep their per-guest
`[workspace]` sentinels and remain separate workspaces; only the build output
is shared, so dependency compilation is reused across guests. The location
inherits the existing `**/target/` gitignore rule and the CI `./target` cache.

### Lock convergence
The property that all guest lockfiles resolve the same version of any shared
crate within a semver-compatibility line. Divergence is reported by
`cargo xtask build-guests --check` as staleness (exit `1`), one deterministic
line per diverging crate, and is repaired by `--sync-locks`. Semver-major
coexistence inside one lock is not divergence.

### False green
A test that passes without exercising the behavior its name claims to verify —
through a self-referential expectation, a loop over an empty population, a
silently skipped fixture, or an assertion about the test's own scaffolding
rather than production output. A false green is worse than a missing test: a
missing test is a known hole, while a false green is a hole that reports itself
as coverage. Green means "the assertion executed and held", never "the behavior
is covered".
_Avoid_: fake test, vanity test, coverage theater.

### Compile witness
A test whose value is that an expression compiles, links, or is exported —
protecting the existence of an API surface (a re-export, a constructor, a trait
impl, a WIT export) rather than any runtime behavior. It carries no meaningful
runtime assertion, and deleting its body can delete the only use of an API that
Cargo would otherwise type-check. A legitimate but weak form of coverage: it
must be marked as a witness (waived under the test-quality gate) and can never
substitute for behavioral coverage of the same surface.
_Avoid_: smoke test (when behavior is claimed), API test.

### Production oracle
The independent source from which a test derives its expected value: a
documented contract, an analytic derivation, or a recorded independent
reference. The production function under test is not a valid oracle for itself,
and neither is a test-local mirror of its algorithm. Legitimate exception: an
encode/decode roundtrip pair, where the two directions are different functions
and the assertion is that they invert each other. A second, distinct
legitimate pattern is a determinism pin — calling the same function twice with
identical inputs and comparing the results — which claims stability, not
correctness, and never substitutes for an independent expectation.
_Avoid_: self-test, mirror.

### Adoption reference
A preserved ordinary-mode output for a fixed supported job, used to judge
whether a proposed execution mode preserves that job's output. Establishes
equivalence to ordinary behavior, not independent geometric correctness or
acceptance of the proposed mode.
_Avoid_: correctness oracle (for an ordinary-generated reference).

### Reference freeze
The boundary after which a reference set's identity is fixed before evaluating
the proposed execution mode. A changed reference belongs to a new preparation
attempt, not a repair of the evidence for a comparison already underway.

### Loud skip
The discipline governing fixture-dependent coverage: a test that cannot obtain
its fixture must fail loudly, or be explicitly gated behind a feature or
environment marker that excludes it from default runs. A silent early return on
a missing fixture converts a coverage hole into a permanently green test.
_Avoid_: soft skip, graceful degradation (of a test).

### Negative control
A deliberately corrupted input run against a shared comparator, detector, or
oracle to prove that the oracle can fail. Distinct from a negative test of
production behavior: a negative control tests the test infrastructure. A
comparator with no demonstrated negative control may be incapable of detecting
the very defect it exists to catch.
_Avoid_: negative test (when the production rejection path is what's tested).

### Roster check
An assertion over a hand-maintained enumeration of names (fields, stages,
passes, variants) that cannot detect an addition it never listed. Contrast with
derived discovery, where the expected set is read from an authority (schema,
manifest, registry) at use time. A count pin can be a legitimate contract when
it pins a documented wire format or schema version; an incidental roster is a
false-green vector because it stays green while the real set drifts.
_Avoid_: census (of production symbols), inventory assertion.
