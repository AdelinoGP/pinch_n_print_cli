# Visual Pipeline Debugging

`pnp_cli visual-debug` produces a visual-debug bundle: deterministic PNGs and
a `manifest.json` index for selected pipeline stages and layers. It is intended
for geometry-defect investigation, not timing or module-DAG analysis.

The complete design contract is `docs/specs/_OLD/visual-pipeline-debug.md`
(archived superseded spec, retained for the design write-up).

## When To Use It

Use visual debugging when a report says that a perimeter, infill region,
support, travel, or final toolpath looks wrong and the question is where that
shape first changes. Use `debug-pipeline` instead for slow slices, DAG edges,
claims, and manifest validation. The two tools are independent.

## Request Shape

The command consumes a versioned JSON render request and writes a directory:

```text
pnp_cli visual-debug --request visual-debug.json --output target/visual-debug
```

The request selects source mode, layers, post-stage taps, visualization types,
and `resolution_scale`. Source modes are mutually exclusive:

- Model mode runs only the pipeline dependency closure required by the taps.
- G-code mode parses an existing final G-code artifact.

`layers` is a list of selectors resolved against the schedule (model mode:
`LayerPlanIR.global_layers`; G-code mode: parsed `;Z:` markers). Each element
is one of:

- an integer index — `0`, `12`;
- an inclusive `{ "start": S, "end": E }` range — e.g.
  `"layers": [0, { "start": 12, "end": 15 }]`; the range object rejects
  unknown fields rather than silently parsing as an empty detail;
- a z-only detail selector that resolves to the layer at a printed Z (exact
  shape in `docs/specs/_OLD/visual-pipeline-debug.md` and the validator).

Layers are anonymous — there is no name selector. Selection **fails closed**:
an unknown visualization kind, a legacy composited `diagnostic_overlay` on a
G-code source, a name selector, or a selector that resolves to no real layer
is rejected before any render or bundle write. No requested visualization or
layer is ever silently dropped from a successful bundle.

## Schema 1.1.0 — Tool Colors And Isolated Overlays

`schema_version: "1.1.0"` adds per-visualization options. A `"1.0.0"` request
keeps its exact prior behavior; the new options under `"1.0.0"` are rejected
(`OptionRequiresSchema11`), never silently ignored.

**Tool coloring** — on `filled_areas` / `filament_lines`:

```json
{"type": "filament_lines",
 "options": {"color_by": "tool", "tool_color_source": "palette"}}
```

- `color_by`: `"role"` (default, the fixed semantic legend) or `"tool"` —
  geometry is colored by the entity's resolved tool index
  (`PrintEntity.tool_index` on typed captures; tracked `T<n>` on a G-code
  source). Rejected (`ToolColorUnavailable`) on taps whose IR carries no tool
  assignment — only `Layer::PathOptimization`-family (LayerCollection),
  `PostPass::LayerFinalization`, and `PostPass::GCodeEmit` captures qualify.
- `tool_color_source`: `"palette"` (default — a fixed high-contrast 8-color
  per-index palette, deliberately NOT real filament colors) or `"filament"`
  (the config `filament_colour` hex list; unresolvable entries fall back to
  the palette; a standalone G-code source always resolves to the palette).
  The manifest's `tool_palette` table records the exact RGB per tool.

**Isolated overlays** — on `diagnostic_overlay`:

```json
{"type": "diagnostic_overlay",
 "options": {"overlays": ["travel", "seams", "retractions", "z_hops", "tool_changes"]}}
```

Each named overlay renders as its **own image**: the base geometry painted
uniformly faint gray, with only that event class's glyphs on top — never a
composited clutter of all overlays. Every rendered event is also mirrored
verbatim into that image's manifest entry as `overlay_events` (positions,
lengths, heights, tool indices, travel polylines + total length in mm), so an
agent can reason numerically from the manifest and use the PNG only as
confirmation.

Glyphs are distinguished by **shape**, not color alone (legend `1.1.0`):

| Event        | Glyph                                                    |
|--------------|----------------------------------------------------------|
| seam         | filled circle (red)                                      |
| retraction   | down-triangle (magenta)                                  |
| unretraction | up-triangle (green)                                      |
| z-hop        | diamond (purple)                                         |
| tool change  | filled square (near-black)                               |
| travel       | dotted polyline (blue), open-circle origin, filled-dot destination |

Overlay availability is tap-dependent and fails closed
(`OverlayUnsupportedForTap`) when the tap's IR has no source field for the
event class (a present-but-empty field renders a valid zero-event image):
LayerCollection/LayerFinalization taps support travel/retractions/z_hops/
tool_changes; `Layer::Perimeters` and `PrePass::SeamPlanning` support seams;
`PostPass::GCodeEmit` supports travel/retractions/tool_changes. The G-code
source supports every overlay except `seams` (final G-code carries no seam
marker); its retract/unretract detection covers inline-E moves and firmware
`G10`/`G11`, z-hops are Z-only lifts above the layer's base Z, and tool
changes come from `T<n>` lines.

Wipe visualization is deliberately absent: no per-move wipe geometry exists
in the captured IR yet. Modifier-volume visualization is likewise deferred
(`ModifierVolume` is not captured by any tap; modifier influence is visible
indirectly via RegionMapping's config tint).

The default resolution is 1024 x 1024. `resolution_scale: 2` uses four times
as many pixels; `resolution_scale: 3` uses nine times as many. Select the
smallest scale that makes the suspected feature visible to avoid unnecessary
image context cost.

## Silhouette Side Views (schema 1.2.0)

`schema_version: "1.2.0"` adds the `silhouette` visualization: a **side-on
projection** of the print, rendered in a vertical plane rather than looking down
at one layer. Every other view in this document answers "what does layer N look
like"; a silhouette answers "how do these layers stack, and where do the
interface bands sit". Read it as a projection, not a section.

```json
{"schema_version": "1.2.0",
 "visualizations": [
   {"type": "silhouette", "tap": "Layer::Slice", "options": {"view": "front"}}
 ]}
```

`options.view` selects the projection plane:

| `view`     | Plane | Horizontal axis |
|------------|-------|-----------------|
| `"front"`  | X–Z   | X (default when `view` is omitted) |
| `"side"`   | Y–Z   | Y |

Silhouette projections use the existing Projector transform for the selected
horizontal axis and Z; the silhouette renderer must not define a second
world-to-pixel transform.

An unknown `view` value is rejected, and `view` on a non-silhouette
visualization is rejected. An explicit `view` key under a declared `"1.0.0"` or
`"1.1.0"` schema is **hard-rejected naming `"1.2.0"`** — it is never silently
tolerated, and the `silhouette` kind itself is likewise rejected naming
`"1.2.0"` under those schemas.

**One plane per bundle.** Silhouette never mixes with `filled_areas`,
`filament_lines`, or `diagnostic_overlay` in one request, and every silhouette
spec in a single request must resolve to the **same** `view`. This is what lets
the whole bundle share one byte-identical `world_bounds_mm`; render front and
side as two separate bundles. `frame: "plate"` plus silhouette is also rejected
— a plate frame is an XY footprint and has no Z meaning.

### Supported And Rejected Taps

Supported in this release: `Layer::Slice`, `PrePass::PaintSegmentation`,
`Layer::PaintRegionAnnotation`, `PrePass::SliceTransform`,
`PrePass::SlicePostProcess` (all `CapturedIr::Slice`),
`PrePass::SupportGeometry`, `PrePass::RegionMapping`, `PrePass::OverhangAnnotation`,
`PostPass::LayerFinalization`, and `PostPass::GCodeEmit`. Every other tap is
rejected with a named reason rather than rendered empty — including
`Layer::Perimeters` and the other per-layer arena taps, `PrePass::MeshAnalysis`,
and `PrePass::SeamPlanning`.

| Tap | Silhouette semantics |
|-----|----------------------|
| `PrePass::RegionMapping` | Joined per-region slabs `[z − effective_layer_height, z]`; deterministic `tint class` paint order is ascending RGB of the region config tint, with overlapping classes painting the larger tint last. Unjoined entries are warned and skipped. |
| `PrePass::OverhangAnnotation` | Per-`quartile` band colors paint in ascending quartile order (Q1–Q4, most severe last and winning overlaps), with slab heights from SliceIR-derived height classes, never schedule Z-diffs. Bridge/overhang XY footprints are deliberately excluded because they have no honest Z attribution. |

`options.composited_overlays` is now **accepted** in schema 1.2.0 for seam
overlays — see "Seam overlays" below. `color_by: "tool"` is supported; see "Tool-Colored
Silhouettes" below. Silhouette on a standalone **G-code source** is also
supported — see "Standalone G-code Silhouettes" below.

### Seam overlays

Seams are Z-sensitive (seam towers, layer-to-layer drift), so side views can
draw the committed seam plan as glyphs. Seams are **model-source only** and come
straight from the blackboard's committed `SeamPlanIR` (`chosen_candidate.point`,
in mm) — a silhouette never re-derives or guesses a seam, and `SeamPlanIR`
remains rejected as a silhouette *tap*. Two forms exist, both requested through
the silhouette spec's `options`:

- **Isolated overlay** — `options: {"overlays": ["seams"]}`. Renders one extra
  image per (tap, view) named
  `images/{sanitized_tap}_silhouette_{view}_overlay_seams.png` (for example
  `images/Layer__Slice_silhouette_front_overlay_seams.png`), emitted once
  regardless of `color_by` (the base is a uniform faint gray, `FAINT_BASE`
  `[210,210,210]`, so role and tool groups share it). The glyphs are the
  legend-1.1.0 red filled circles (`[220,0,0]`) at the seams' projected
  (horizontal, z) positions, and every rendered seam is mirrored into the
  entry's `overlay_events`.
- **Composited overlay** — `options: {"composited_overlays": ["seams"]}`.
  Draws the same glyphs **onto the colored silhouette base image itself** — no
  extra file. The entry carries `"composited_overlays": ["seams"]` plus the same
  `overlay_events` mirror. A spec may carry **both** options; the isolated
  image and the composited base then coexist without filename collision.

Seam events in `overlay_events` carry a `z` field (mm) on silhouette renders.
This field is additive: schema 1.0/1.1 output never contains `z` on seam
events, and the top-down isolated-overlay seam events stay `z`-less. Only
seams whose layer was rendered draw — events are filtered by the
scheduled/rendered layer set, filtered in the seam plan's source order, and
`chosen_candidate` is the only position that draws.

**R9 validation (all named errors, never silent tolerance):** `overlays` and
`composited_overlays` on a silhouette accept only `"seams"`; travel, retraction,
z-hop and tool-change glyphs have no silhouette story (they need their own Z
story) and are rejected. `composited_overlays` is silhouette-only and
model-source-only — the gcode source rejects both seam forms with
`OverlayUnsupportedOnGcode`, and other Kinds reject `composited_overlays`. It is
1.2.0-only: a declared 1.1.0 (or a stray key under 1.0.0) request is rejected
naming `"1.2.0"`, and an empty list is rejected. Silhouette specs that resolve
to the same (tap, view, color mode) must agree on both overlay options —
conflicting demands for one base filename are rejected. A seams request whose
pipeline committed no seam plan fails closed with an error naming the seam plan
— never a silently glyph-less image.

For clarity, silhouette `options.overlays` is rejected as `InvalidOverlays`,
while `diagnostic_overlay` seams and silhouette `composited_overlays` use
`OverlayUnsupportedOnGcode` where applicable.

**Visibility caveat:** the fixed red glyph can blend into similar hues in a
tool-colored palette (glyph color is identical across role and tool palettes by
design — the legend does not fork per palette). The isolated form is the
legibility escape hatch. A seam above a sub-pixel-height slab band can also
appear to float over the background; its Z is real and honest.

### Postpass Silhouettes And The Single Whole-Print Capture

`PostPass::LayerFinalization` is a supported silhouette tap. A silhouette bundle
uses a **single whole-print capture**: one `StageCapture` carries the finalized
`Vec<LayerCollectionIR>` once. It never stores one whole-print clone per layer,
which would scale to an out-of-memory failure on large models. The per-layer
capture rows read by top-down consumers are unchanged and byte-stable.

Finalized-layer slabs are schedule-Z-diff slabs: each layer occupies
`[previous finalized layer z, own z]`, with the first finalized layer starting at
`0`. These are the only heights a finalized layer can honestly attest to because
`LayerCollectionIR` carries no per-region `effective_layer_height`. For a
postpass silhouette entry, `layers_rendered` is the resolved selection intersected
with finalized layer indices, compressed into maximal inclusive ranges.

`PostPass::GCodeEmit` is likewise a whole-print postpass tap, but renders the
**pre-rewrite** emit IR: the typed `GCodeIR` before `PostPass::GCodePostProcess`
rewrites it — the tap's unique value. A defect visible here yet absent from the
final `.gcode` localizes to the postprocess modules. Widths are recovered from
consecutive accumulated `Move.e` positions: Δe by differencing; an `e: None`
travel carries the carried position but contributes no interval; and a negative
delta — an inline purge retract — is non-extruding, contributes no segment,
while the carried position still updates through it. Each move is bucketed by
**Z-containment** (containment first: `z_bottom < z ≤ z_top`): a move whose Z is
outside every schedule slab draws at the nearest slab with a W4 warning naming
the affected Z, whereas a move contained in an unselected slab draws nothing —
that is selection, not loss. This E-inversion is **testable mainly against itself**: it is a second inversion, deliberately separate from the standalone
G-code source's parser-based one, and is anchored externally by the emitter
round-trip test. Images are
`PostPass__GCodeEmit_silhouette_{view}[_tool].png`.

LayerFinalization projects each consecutive `Point3WithWidth` pair and inflates
its horizontal interval by each endpoint's width/2; paths with fewer than two
points and travel moves draw nothing. Role paint order is non-support roles
ascending by role name, then `SupportMaterial`, `SupportBaseInterface`, and
`SupportInterface` last. The captured `GCodeIR` is emitted with the model
source's resolved configuration, including `filament_diameter`, so E-derived
widths reflect the request rather than emitter defaults.

### Manifest Shape

A silhouette entry carries `"visualization": "silhouette"`, `"view"`,
`"layers_rendered"`, and `"world_bounds_mm"`, and **omits `"layer_index"` and
`"layer_z"` entirely** — a silhouette spans layers, so there is no single layer
to name.

```json
{"visualization": "silhouette",
 "view": "front",
 "layers_rendered": [{"start": 0, "end": 11}, {"start": 20, "end": 24}],
 "world_bounds_mm": {"min_x": -2.0, "max_x": 62.0, "min_y": -2.0, "max_y": 41.5},
 "png_path": "images/Layer__Slice_silhouette_front.png"}
```

`layers_rendered` is a list of **inclusive** `{"start", "end"}` ranges: the
maximal runs of consecutive rendered layer indices, ascending, non-overlapping,
and lossless — every rendered layer appears in exactly one run.

`world_bounds_mm` reuses the top-down bounds object, but **inside a silhouette
bundle its `min_y`/`max_y` carry Z millimetres**, while `min_x`/`max_x` carry X
(`view: "front"`) or Y (`view: "side"`). Do not read a silhouette's `min_y` as a
Y coordinate.

`legend_version` for a `1.2.0` bundle is still `"1.1.0"`: silhouettes add fill
classes, not glyphs. `1.0.0` and `1.1.0` manifests are byte-unchanged by this
schema, and a G-code layer with no `;Z:` marker still serializes
`"layer_z": null`.

Entry ordering is deterministic but mildly surprising: `Layer::Slice` is not a
`STAGE_ORDER` member (the scheduler stage is `PrePass::Slice`), so a
`Layer::Slice` entry sorts **after** `PrePass::SlicePostProcess`. That is observed,
correct ordering — not an unsorted manifest.

### Filenames

One image per `(tap, view)` group, written as
`images/{sanitized_tap}_silhouette_{view}.png` — e.g.
`images/Layer__Slice_silhouette_front.png`. Duplicate specs collapse into a
single group, and no two entries in a bundle ever share a `png_path`. A
 tool-colored silhouette adds the `_tool` suffix after the view suffix, for
 example `images/PostPass__LayerFinalization_silhouette_front_tool.png`.

### Framing And Scale

The Z frame is **model-wide**, exactly as the XY viewport is: it is taken from
`MeshIR::build_volume`, unioned with the captured geometry so nothing is
clipped, then margined. Selecting a layer subset therefore does **not** zoom the
image — two bundles over the same model record byte-identical `world_bounds_mm`
regardless of which layers each selected, which is what makes them directly
comparable.

Because selection cannot zoom, `resolution_scale` is the only lever for detail:
**for interface-band inspection on tall models, raise** `resolution_scale`
rather than narrowing the layer selection, which will not change the framing at
all. Select the smallest scale that makes the band visible.

### Paint Order And The Occlusion Caveat

Fill classes paint in one fixed order, back to front:

1. `SliceRegion` (body) / `Support` (body)
2. `SupportRaft`
3. `SupportBaseInterface`
4. `SupportBottomInterface`
5. `SupportInterface` (last, always on top)

**A silhouette is a projection, not a section — overlapping structures
occlude.** Where a later class overlaps an earlier one in the projected
interval, the later class's colour wins and the earlier class's extent is
hidden. When overlap actually occurs, the manifest entry carries a per-entry
occlusion warning naming the affected layer count; when no overlap occurs there
is no warning at all, so this caveat is your only notice that a hidden extent is
possible. Never conclude a body region is missing from a silhouette alone.

For a tool-colored silhouette, this caveat applies **per tool**: a later tool's
fill occludes an earlier tool's entire slab area wherever their projected areas
overlap. Paint order is ascending tool index, so an earlier tool's hidden extent
cannot be recovered from the image alone.

Vertical extents come from per-region slabs, never a uniform one. For the
Slice-family taps each region's slab is `[z − effective_layer_height, z]`
**per region**, so a catch-up region's slab bottom correctly reaches below its
neighbours'. For `PrePass::SupportGeometry` the slabs come from the layer
schedule. Holes never split a projected interval (the contour is what is
projected), and touching intervals merge into one run.

### Warnings Inventory

Nothing is ever inferred or inflated: sub-pixel bands are **not** inflated to a
minimum pixel width, and every omission is either a named warning or a named
rejection.

- **W1 — raft.** Raft entries are identified by the explicit `is_raft` marker
  and use positive indices in `0..support_raft_layers-1`. Negative indices are
  off-grid support rows, not raft layers; the warning names any such skipped
  rows. Tracked as an open deviation in `docs/DEVIATION_LOG.md`.
- **W2 — coarse support geometry.** Non-empty coarse `SupportGeometryIR.entries`
  are skipped; the warning names the count. Emit-schedule entries span multiple
  model layers (the `u32::MAX` sentinel denotes intermediate layers) and cannot
  be honestly drawn on single-layer slabs — inspect them via the top-down view
  instead.
- **W3 — unusable layer Z (G-code source only).** A layer whose `;Z:` marker
  duplicates or decreases relative to the previous accepted marker, or which
  carries no `;Z:` marker at all, is skipped entirely; the warning names the
  offending layer index and the Z values involved (or the marker's absence).
  See "Standalone G-code Silhouettes" below.
- **W4 — out-of-slab Z on an emit silhouette.** A `PostPass::GCodeEmit` move
  whose Z is outside every schedule slab is drawn at the nearest slab; the
  warning reads
  `gcode emit: extruding move at z=... outside every schedule slab; drawn at
  nearest slab ...` and names the affected Z. Containment is checked **first**:
  a move contained in an unselected slab draws nothing and emits no warning —
  selection, not loss.
- **Occlusion.** Per-entry, as described above, only when overlap occurred.

### Tool-Colored Silhouettes

`options.color_by: "tool"` is legal on silhouettes. The R7 `tool_color_source`
rules are unchanged: `tool_color_source` still requires `color_by: "tool"`, and
its values remain `"palette"` or `"filament"`. A capture with no tool assignment
(for example, a blackboard tap such as `Layer::Slice`) fails closed with
`ToolColorUnavailable`, and the error names the tap. Tool fills paint in
ascending tool-index order, the manifest emits a `tool_palette` table, and the
filename uses the `_tool` suffix described above.

The occlusion caveat is per tool: in an overlap, a later tool's fill occludes an
earlier tool's entire slab area. A tool-colored silhouette is therefore a
projection of tool-painted slabs, not a section that can reveal every tool's
full extent.

### Standalone G-code Silhouettes

A silhouette also renders from a standalone `.gcode` source, with no model and
no pipeline stages behind it. The projection, view options, paint order, and
occlusion caveat are exactly as above; what differs is where the slabs and the
segment widths come from, and both are derived from the file's own contents.

**Slabs come from `;Z:` markers only.** A layer's slab is
`[previous accepted ;Z: marker, this layer's z]`, and the **first** accepted
marker yields `[0, z]` — the first slab's bottom is always 0, never a
marker-delta guess. No layer-height config comment, no interpolation, and no
neighbour guess ever produces a slab.

**Unusable Z fails closed (W3).** A layer whose marker duplicates or decreases
against the previous accepted marker, or which has no `;Z:` marker at all, is
**skipped**: it contributes no pixels, it is excluded from `layers_rendered`,
and it does **not** advance the carried marker. A W3 warning names the layer
index and the Z values (or the marker's absence). A guessed slab is the
misleading-image failure mode, so the layer is dropped instead.

The first `;Z:` marker is accepted only when finite and greater than zero;
otherwise W3 applies and no slab is created. Unclassified intervals are painted
gray `[128,128,128]` before role/tool classes. Successful fallback-width renders
emit warnings naming the cause, count, and limitation. Repeated unsupported
constructs retain the first occurrence and line; duplicates collapse into one
count-bearing summary ordered by first occurrence. A warning is emitted when
vertical data is below 1% of canvas height; axes remain uniformly scaled.
Source parse failures identify valid `source.kind` values and explain that
visualization entries use `type`.

**Widths are flow-derived, per move.** Each extruding move's width comes from
inverting our emitter's rectangular extrusion model:

```
w = Δe × A_filament / (L × h)
```

`A_filament = π × (d/2)²`, with `d` read from the file's own
`; filament_diameter = …` config comment; `h` is the layer's slab height; `Δe`
is the per-move E delta, honouring `M82` absolute / `M83` relative modes and
`G92 E` resets. This is deliberately unlike `filled_areas`, which never derives
width from E and keeps `gcode_line_width_mm` **mandatory**: a side view's whole
value is showing real per-move deposition, and a single uniform width would
flatten exactly the signal you opened the view to see.

**`gcode_line_width_mm` is a fallback, not an override (D14).** When supplied in
the request it is used **only** for moves whose width is underivable; it is
never preferred over a derivable width. A move is underivable when the file
carries no usable `filament_diameter` comment, or when the move sits at or after
an `M200` line.

**Underivable and rendered, with no fallback, is an error (R8).** Such a move
fails the command with an error naming the missing datum and the
`gcode_line_width_mm` remedy, and no bundle content is written. Evaluation is
**lazy and per rendered move, in parse order**, so a layer selection that avoids
the poisoned moves still succeeds and partial inspection of a damaged file stays
possible. A later selection over the same file can therefore fail where an
earlier one passed; that is deliberate, not a flake.

**`M200` is a poison marker, not a supported mode.** From its source line
onward, flow derivation is refused rather than approximated — inverting the
linear-E model over volumetric E values silently produces wrong widths.

**The width shown is deposited width**, reconstructed from the file's own E
values: a move printed with a low `flow_factor` renders genuinely thin. **Do not
cite the silhouette as a width-measurement tool** — it shows what the G-code
asks the printer to deposit, not a measured extrusion. The `PostPass::GCodeEmit`
width recovery is the same inversion over the emit `Move.e` stream (see the
GCodeEmit paragraph above), not a separate model.

**Foreign files carry a systematic bias.** The inversion assumes our emitter's
rectangular cross-section. Foreign slicers commonly model a stadium
(rounded-end) cross-section, so widths reconstructed from a foreign `.gcode` are
still derived from that file's own data, but are not a cross-slicer-comparable
measurement. The `PostPass::GCodeEmit` E-differencing inversion carries the same
rectangular-model bias.

**Multi-tool diameters.** `; filament_diameter = …` may carry a comma-separated
per-extruder list; a segment uses the entry at its tool index, **clamped to the
last entry** when the tool index exceeds the list. A malformed comment — any
unusable entry — is rejected wholesale rather than parsed partially, because the
list is extruder-indexed and a hole would misattribute diameters.

**Tool colouring is palette-only.** `options.color_by: "tool"` is supported here
and always resolves to the fixed default palette; a standalone `.gcode` resolves
no printer or filament config, so the entry records
`"tool_color_source": "palette"`.

**Bundle shape.** Images are `images/gcode_silhouette_{view}.png` and
`images/gcode_silhouette_{view}_tool.png`. The manifest entry carries
`"source": "gcode"`, `"tap": ""` (a standalone G-code source has no pipeline
taps, and naming any tap on a G-code silhouette is rejected),
`"visualization": "silhouette"`, `"view"`, `"layers_rendered"` as inclusive
`{start, end}` ranges, `"gcode_parser_version"`, and `"world_bounds_mm"`; it has
no `"layer_index"` / `"layer_z"` keys. Framing is whole-file and
**selection-independent**: a layer-subset request and an all-layers request over
the same file record identical `world_bounds_mm`.

## Layer Schedule Readout (schema 1.3.0)

`schema_version: "1.3.0"` (config-scope-resolution packet 09) is a strict
superset of `1.2.0`: everything a 1.2.0 request accepts stays accepted, and the
manifest gains one additive optional field, `scheduled_layer_zs`.

```json
{"schema_version": "1.3.0",
 "scheduled_layer_zs": [0.2, 0.4, 0.5, 0.6, 0.7, 0.8, 1.0]}
```

`scheduled_layer_zs` is the resolved layer-top Z schedule the model-source
pipeline actually ran, in millimetres, ascending — one entry per
`LayerPlanIR.global_layers` element, each entry that layer's **top** Z. A layer
whose config ranges changed the layer height (see the layer-range scope in
`docs/02_ir_schemas.md`) therefore shows up as the mixed sequence, not the
uniform grid the same model would produce without ranges.

The field is emitted **only** for a model source under a declared `1.3.0`
**or later** request — `1.3.0` and every later declared version (`1.4.0`
today) carry it — and only when the request resolved at least one tap. It is
absent (the JSON key is skipped entirely, never `null`) for a standalone
G-code source, whose bundle has no `LayerPlanIR`, and for a model request
with no taps, which never resolves a schedule. `1.0.0`/`1.1.0`/`1.2.0` model
requests keep emitting byte-identical manifests with no `scheduled_layer_zs`
key.

`legend_version` for a `1.3.0` bundle is still `"1.1.0"`: the schedule readout
adds no glyphs.

## Prepared plan XY views (schema 1.4.0)

`schema_version: "1.4.0"` (layer-module-preparation packet 06) adds a fourth,
non-scheduler tap class: a **post-Ready committed preparation snapshot**. A
layer-preparation owner publishes the snapshot after its plan reaches `Ready`;
it is not a stage id, not a Blackboard slot, and not `LayerArena` data, so it is
requested through its own selector and rendered by its own visualization kind.
Everything a `1.3.0` request accepts stays accepted; a preparation selector or
`preparation_geometry` under any earlier declared version is rejected naming
`1.4.0` (`PreparationRequiresSchema14`), never silently ignored.

A mixed request names the preparation tap and an ordinary scheduler-stage tap,
each with the visualization kind that applies to it:

```json
{"schema_version": "1.4.0",
 "source": {
   "kind": "model",
   "model": "resources/regression_wedge.stl",
   "config": "config.json",
   "module_dirs": ["modules/core-modules"]
 },
 "layers": [0],
 "taps": [
   {"preparation": {"module_id": "test.preparation-visual", "view": "probe_xy"}},
   {"id": "Layer::PathOptimization"}
 ],
 "visualizations": [
   {"type": "preparation_geometry"},
   {"type": "filament_lines"}
 ],
 "resolution_scale": 1,
 "frame": "model"}
```

A preparation tap is exactly `{"preparation": {"module_id": ..., "view": ...}}`.
`module_id` and `view` are exact, nonempty strings — the selected owner's module
id and one of that owner's declared projection views — matched verbatim, never
normalized. Extra keys, a missing field, an object mixing `id` with
`preparation`, and a non-object payload are hard errors: there is no untagged
fallback that could reinterpret a preparation selection as a legacy `Detail`
stage and drop it.

`preparation_geometry` accepts only the top-down plane: an omitted `options`,
or `{"view": "xy"}`. `"front"`, `"side"`, and 3D projections are rejected as
`PreparationUnsupportedDimension`; `base`, `color_by`, `tool_color_source`,
`overlays`, and `composited_overlays` do not apply to a committed snapshot and
are rejected as `InvalidPreparationSelector`; an unknown key is rejected by the
strict options parse as `InvalidVisualizationOptions`.

The tap/visualization pairing is one-to-one, never the Cartesian product: a
preparation tap without `preparation_geometry`, and `preparation_geometry`
without a preparation tap, are both `InvalidPreparationSelector`. Stage taps
keep a stage visualization and stage visualizations keep a stage tap. A
preparation tap on a standalone G-code source is
`PreparationUnsupportedSource`: that source carries only the final toolpath and
has no preparation lifecycle.

A preparation tap combined with a postpass tap (`PostPass::LayerFinalization` or
`PostPass::GCodeEmit`) is rejected with a named capture error instead of running
the whole-print postpass closure. The preparation visual path disposes the print
scope after preparation, so a truncated postpass capture would fabricate
whole-print execution evidence; postpass closure remains an ordinary
stage-tap-only feature.

### Bundle Shape

A bundle that names at least one preparation tap is serialized by the
preparation companion. Its common manifest fields are unchanged; two top-level
axes are added:

- `executed_preparation` — actual owner execution evidence, documented in
  `docs/17_agent_debugging.md`. It is not filtered to the rendered layers.
- `rendered_layer_indices` — the global layer indices selected for rendering.
  It is not execution evidence.

Only a preparation bundle carries those two keys. A stage-only request under
`1.4.0` keeps the legacy manifest, and `1.0.0`–`1.3.0` manifests are
byte-unchanged (no preparation keys, no preparation entry fields, no repinned
legend string).

A preparation entry adds the committed snapshot's identity and projection:

```json
{"visualization": "preparation_geometry",
 "tap": "Preparation::test.preparation-visual::probe_xy",
 "capture_phase": "preparation",
 "module_id": "test.preparation-visual",
 "module_version": "0.1.0",
 "artifact_identity": "<owner artifact identity>",
 "consumer_stage": "Layer::PathOptimization",
 "view": "probe_xy",
 "projection_schema": "1.0.0",
 "layer_index": 0,
 "layer_z": 1.0,
 "empty": false,
 "png_path": "images/preparation_746573742e7072657061726174696f6e2d76697375616c_70726f62655f7879_layer_0.png",
 "class_legend": [
   {"class": "anchors", "rgb": [31, 119, 180], "point_glyph": "circle", "stroke_px": 2},
   {"class": "domains", "rgb": [255, 127, 14], "point_glyph": "circle", "stroke_px": 2},
   {"class": "paths", "rgb": [44, 160, 44], "point_glyph": "circle", "stroke_px": 2},
   {"class": "remote", "rgb": [214, 39, 40], "point_glyph": "circle", "stroke_px": 2}
 ],
 "typed_capture": {
   "kind": "PreparationProjection",
   "value": {
     "scene_id": "final",
     "view": "probe_xy",
     "classes": ["anchors", "domains", "paths", "remote"],
     "primitives": [
       {"id": "anchor_a", "global_layer_index": 0, "class": "anchors",
        "label": "anchor", "geometry": {"Point": {"x": 10000, "y": 20000}}}
     ]
   }
 }}
```

- `capture_phase` is the exact lowercase phase string `"preparation"` — a
  lifecycle phase, not a `Layer::`/`PrePass::`/`PostPass::` stage id.
- `module_id`, `module_version`, and `artifact_identity` identify the entered
  owner; `consumer_stage` is the scheduler stage that consumes its Ready plan;
  `view` is the owner-declared projection view.
- `projection_schema` is the projection DTO contract (`"1.0.0"`), pinned
  independently of the bundle's request `schema_version` (`"1.4.0"`).
- `layer_index` and `layer_z` are the real selected global layer and its real
  committed schedule top-Z, not an inferred index or a module-supplied Z.
- `empty` is per entry: `true` means this image mirrors zero primitives for its
  layer. See "Empty Is Not Missing" below.
- `class_legend` is derived from the **whole scene's** sorted class list, so a
  subset render keeps the same colors and glyphs as an all-layer render. `rgb`
  is a diagnostic class rank in `TOOL_PALETTE`, never a tool assignment;
  `point_glyph` is `"circle"`; `stroke_px` is a screen-pixel style scaled by
  `resolution_scale`, never a physical deposition width.
- `typed_capture` has exactly `kind`/`value`, with `kind`
  `"PreparationProjection"` and `value` exactly `scene_id`, `view`, `classes`,
  `primitives`. Only `primitives` is filtered to the entry's layer; `scene_id`,
  `view`, and `classes` stay the whole-scene values, so the same snapshot
  mirrored across layers is comparable. No private plan, store, piece, codec,
  payload, or handle field is present, and no primitive is an extrusion claim
  (no width, tool, volume, or `InfillIR` label).

The entry also keeps the common `viewport`, `legend_version`, and
`world_bounds_mm` fields. In a mixed bundle `world_bounds_mm` is byte-identical
to the ordinary stage entry's, because both were projected through the one
bundle-wide frame.

Filenames are reversible lowercase hex of both identities:
`images/preparation_{module_hex}_{view_hex}_layer_{index}.png`. Every UTF-8 byte
is encoded, so two owners or views that sanitize to the same `_` string can
never collide. A bundle's legacy entries keep their original paths and entry
shape; preparation entries follow them, sorted by
`(module_id, view, layer_index)`.

### Framing And Paint Order

The bundle-wide viewport is shared by every entry in a mixed bundle. `frame:
"model"` (the default) unions the **full model** with the **full requested
scene** — every selected owner/view snapshot, not only the rendered layer — and
adds the fixed 2 mm margin. Selecting a layer subset therefore changes neither
`world_bounds_mm` nor `class_legend`: a layer-0 image from a subset bundle and
the layer-0 image from an all-layer bundle are directly comparable.
`frame: "plate"` frames the bed polygon exactly, with no geometry union, so a
small part renders small; the preparation snapshot makes no bed claim beyond
the resolved `printable_area`.

Preparation shapes paint back to front in a fixed order: filled polygons,
unfilled polygon outlines (contour and hole rings), polylines, points, then
labels. Within each kind, primitives are sorted by `(class, id)`, so a fill can
never erase a point glyph and two runs over one scene paint identically. Points
are diagnostic circles (4 screen pixels in radius at `resolution_scale: 1`) and
polylines/outlines are 2-pixel strokes, scaled with `resolution_scale`; the
manifest's `point_glyph` and `stroke_px` mirror those presentation values, not
physical bead widths. A filled polygon retains its holes; an unfilled polygon
paints the contour and each hole as an outline.

### Execution And Rendering

`executed_preparation` answers "which owners actually ran and reached Ready";
`rendered_layer_indices` answers "which layers this bundle drew". They are
separate axes: owner execution is whole-print evidence and does not change when
the rendered layer subset changes, and a preparation-only bundle renders layers
with no executed Layer stage at all. The manifest's `executed_stage_ids` and
`executed_layer_indices` remain the scheduler-stage axes; a preparation-only
capture leaves them empty because it never enters the Layer stages.

### Empty Is Not Missing

An **explicitly completed empty scene** is a valid success: the owner published
a scene with zero primitives, the entry records `"empty": true`, its
`typed_capture.value.primitives` is `[]`, and the bundle still writes a real PNG
(background only). A **missing** completion is not empty: it fails the request
with `PreparationProjectionRejected` carrying the typed
`PreparationProjectionError::MissingScene` reason, and no successful bundle is
written. A missing scene never becomes `empty: true`.

### Lightning private preparation migration

The legacy path is retired.
The selected `com.core.lightning-infill` artifact plans during `prepare_print` from typed committed
regions, region configs, and layer plan, publishing one private `lightning-layer-{global_layer_index}` piece per schedule layer.
Ordinary `Layer::Infill` consumers require and decode their own layer's piece through the module's own decoder.
The `planning_geometry` view publishes scene `lightning-plan` from the same in-memory plan as those pieces,
committed in the same transaction. Its classes are `planning_domain` (Polygon, holes preserved),
`tree_branch` (open Polyline), and `tree_root` and `grounding` (Point).
Capture-off allocates nothing for the projection. An explicitly requested empty plan publishes
`primitives: []` with its classes declared; empty is not missing.
The scene is a typed diagnostic projection, not a public IR or a decoder for private pieces.
This records behavioural equivalence to the pre-migration producer, moving ownership with no intended output change;
it is not a canonical-parity claim, and the recorded Gate A/B outcomes remain unchanged.

## Framing

Every render is **aspect-preserving**: one uniform scale is applied to both
axes, and the geometry is centered, so the unused axis becomes an even
letterbox band. A square in millimeters always renders square in pixels. Since
the raster is square by default, a wide model (a Benchy footprint is roughly
2:1) fills the width and leaves blank bands above and below — that is correct
output, not a cropping bug.

The viewport is **model-wide**, not selection-wide: it is the model's own XY
extent, unioned with the captured geometry so brim, skirt, and support are
never clipped, plus a fixed 2 mm margin on all four sides. It does **not**
depend on which layers or taps a request selected, so two bundles over one
model are directly comparable — requesting layer 3 and requesting layers 0-50
frame identically. Both source modes use the same transform: a model rendered
from a pipeline tap and the same model rendered from its final G-code line up.

`frame` selects what the viewport is framed to. It is optional and defaults to
`"model"`:

| `frame`   | Viewport                                                     |
|-----------|--------------------------------------------------------------|
| `"model"` | The model's XY extent (default). Fills the raster with the part. |
| `"plate"` | The whole bed. Shows placement; a small part renders small. |

`frame: "plate"` frames the bed **exactly** — it is never widened to the
geometry, or it would stop meaning "the plate" as soon as a part sat near an
edge. Both sources support it, reading the bed from whichever definition that
source has:

- **model**: the resolved `printable_area` config key.
- **gcode**: the `printable_area` comment in the G-code's own config block
  (e.g. OrcaSlicer emits `; printable_area = 0x0,220x0,220x200,0x200`).

A `.gcode` with no `printable_area` has no bed to frame to, so
`frame: "plate"` against it is rejected rather than silently falling back to
model framing.

## Reading A Bundle

Read `manifest.json` before inspecting PNGs. It records each PNG's layer, tap,
view type, shared viewport, source schema/parser version, and warnings. The
manifest's `frame` records what the bundle was framed to; each rendered entry's
`world_bounds_mm` records the shared world-space (mm) viewport it was projected
through — identical across every entry in the bundle, on both source modes.

All images in a bundle share one model-wide XY viewport and a fixed semantic
legend. This makes a missing wall or shifted infill region comparable between
stages. `filament_lines` shows centerlines; `filled_areas` shows polygons or
extrusion-width sweeps; `diagnostic_overlay` adds stage-specific labels.

### Support-family visual inspection (packet 221)

For the tree family, `tree-support-planner` is the visual-debug tap capturing
the structural `SupportPlanIR` (support body / interface roles with family
attribution) before `tree-support` renders it. Inspect the family's plan tap
alongside the final `Layer::Support` output to compare planned vs. emitted
geometry for a given region.

`PrePass::SupportAnalysis` is a host blackboard stage, not a visual-debug tap.
Inspect its `SupportAnalysisIR` evidence through the documented blackboard and
readback mechanism alongside `PrePass::SupportGeometry`.

Typed visual-debug captures serialize `internal_bridge_areas` and the
index-aligned `internal_bridge_angles_deg`. Where applicable, renderers expose
`internal_solid_fill` and `internal_bridge_areas` as distinct geometry
overlays.

Packet 224's closure reconciliation (2026-09-08) records declared-but-unread keys only
after re-derivation against manifest sources, with each confirmed key linked
to its owning follow-on packet. It also explicitly records or resolves the
tree-support manifest `line_width` versus source `support_line_width` mismatch.

Packet 334 adds cross-family routing diagnostics: overlapping demands from
different families are reported with their family, body, demand, and rejection
reason, and the host's routing-cell ownership (same-family union vs.
cross-family positive-area overlap rejection) is structured into these
diagnostics.

### Tap Classes And Execution Closure

`visual-debug` supports the full "Stage Tap Inventory" of
`docs/specs/_OLD/visual-pipeline-debug.md`, not only the per-layer stages. The taps
fall into three capture classes with distinct execution closures; the
manifest's `executed_stage_ids` and `executed_layer_indices` record exactly
what ran for the selected taps:

- **Blackboard-read prepass taps** — `PrePass::MeshAnalysis`,
  `PrePass::SeamPlanning`, `PrePass::SupportGeometry`,
  `PrePass::PaintSegmentation`, `PrePass::RegionMapping`,
  `PrePass::OverhangAnnotation`, `PrePass::SliceTransform`,
  `PrePass::SlicePostProcess`, `Layer::Slice`, and
  `Layer::PaintRegionAnnotation` read a committed,
  whole-print Blackboard slot after the prepass. They run the prepass only,
  with no per-layer arena execution.
- **Per-layer arena taps** — `Layer::Perimeters` through
  `Layer::PathOptimization` — run the truncated per-layer stage closure over
  exactly the selected layers. These `Layer::*` stages have no cross-layer
  correctness dependency, so a non-selected layer is never executed at all,
  not merely un-rendered.
- **PostPass whole-print taps** — `PostPass::LayerFinalization` and
  `PostPass::GCodeEmit` — need the whole print (all layers → finalization →
  post-pass) before their IR exists, so the manifest records whole-print
  `executed_stage_ids`/`executed_layer_indices` even when only a subset of
  layers is rendered. They are the only documented deviation from
  minimal-closure execution.

`layer_expansions` is reserved for a layer the closure had to execute for a
genuine cross-layer correctness dependency even though it was not requested;
each entry names the `layer_index` and a specific, real `reason`. It is empty
for every request today.

Standalone G-code `filled_areas` views require `gcode_line_width_mm` in the
request. Unknown extrusion roles render as `unclassified`; unsupported commands
become warnings rather than guessed geometry.

The command fails closed rather than producing a partial bundle: a rejected
tap or selector aborts before the model or modules load, no `manifest.json` or
PNG is written, and a pre-existing bundle is never mutated. It also rejects a
non-empty output directory unless `--overwrite` is supplied.

## Visual Debugger v2 — Direct G-code Shaded Renders And Compare (Track A)

`pnp_cli visual-debug` also has two direct-G-code subcommands (`render` and
`compare`) that require no request JSON and are 100% additive to the legacy
`--request --output [--overwrite]` bundle mode documented above. They are
implemented in pure Rust with deterministic PNG output; the approved spec is
saved at `docs/specs/visual-debugger-v2.md`.

### `pnp_cli visual-debug render`

```text
pnp_cli visual-debug render --input model.gcode --out out_dir \
  [--view shaded_beads|isometric_3d|cross-section-xz|cross-section-yz] \
  [--layers 0,5,10-20|all] [--color-by role|speed|width|tool] \
  [--ghost-prev-layer] [--show-travels] [--size 1024] \
  [--layer-height MM] [--line-width MM] \
  [--slice-y MM|mid] [--slice-x MM|mid] [--slab-thickness 0.5] \
  [--camera iso-ne|iso-nw|front|side] [--max-layer N] [--z-scale 1.0]
```

- **`shaded_beads`** (default): one PNG per selected layer
  (`shaded_beads_layer_<n>.png`), dark slate `#1e222a` background, OrcaSlicer
  semantic role colors (custom roles hashed through FNV-1a), and shaded
  cylindrical capsules so adjacent beads and sub-mm gaps are visible.
  `--ghost-prev-layer` draws the previous layer underneath at low opacity.
- **Bead width from flow:** filament diameter is read from
  `; filament_diameter = 1.75[,1.75]` or the header form
  `; filament_diameter: 1.75` (default 1.75 mm); layer height `h` comes from
  `--layer-height`, else `;HEIGHT:`, else the `;Z:` delta. For an extruding
  move of XY length `L > 0` and `ΔE > 0`:
  `A = ΔE·π(d/2)² / L`, `w = A/h + h·(1 − π/4)`, clamped to
  `[0.08, 4.0]` mm. When `ΔE == 0` or `h <= 0` it falls back to
  `--line-width` (default 0.4 mm).
- **`cross-section-xz` / `cross-section-yz`:** one vertical slice PNG
  (`cross_section_xz.png` / `cross_section_yz.png`). `--slice-y` selects the
  `Y` plane for XZ; `--slice-x` selects the `X` plane for YZ (`mid` resolves
  to the model bounds midpoint; default `mid`). Extrusions within
  `|coord − plane| <= slab_thickness / 2` (default 0.5 mm) project as shaded
  rounded cross-sections `(w × h)`.
- **`isometric_3d`:** orthographic software renderer with a floating-point
  Z-buffer (`isometric_3d.png`, or one progressive cutaway per selected layer
  named `isometric_3d_layer_<n>.png` when `--layers` is given). Cameras:
  `iso-ne` (default), `iso-nw`, `front`, `side`. `--max-layer N` renders
  layers `0..=N`; `--z-scale` vertically exaggerates Z (and bead height) for
  ZAA / spiral-vase inspection.
- **`--color-by`** (shared by all three views): `role` (default), `speed`
  (modal `F` feedrate heatmap, fixed 0–300 mm/s domain with legend bar),
  `width` (`ΔE`-derived bead width heatmap, fixed 0–1.5 mm domain with legend
  bar), `tool` (extruder index palette). `--show-travels` overlays faint cyan
  travel moves.
- Writes `render_summary.json` (view, color_by, canvas, per-image layer/Z,
  legend metadata, parser warnings) beside the PNGs.

### `pnp_cli visual-debug compare`

```text
pnp_cli visual-debug compare --pnp pnp.gcode --ref orca.gcode --out cmp_dir \
  [--layers ...] [--align-by-index] \
  [--views shaded_beads,isometric_3d,cross_section] [--panel-size 512] \
  [--color-by ...] [--ghost-prev-layer] [--show-travels] \
  [--slice-x ...] [--slice-y ...] [--slab-thickness 0.5] \
  [--camera ...] [--z-scale 1.0] [--layer-height MM] [--line-width MM]
```

- **Layer alignment:** nearest `;Z:` marker by default (ties keep the lower
  reference index; ΔZ reported); `--align-by-index` pairs equal layer indices
  instead. `--layers` filters the PnP layers compared.
- **XY alignment:** both files are framed in one shared viewport after
  aligning PnP's extrusion bounding-box centroid to the reference. The raw
  `(ΔX, ΔY)` shift (`PnP − Ref` mm, and the applied `−raw` shift) is written
  to the summary and the panel header; bed-centering differences do not
  create false coverage diffs.
- **3-panel composite PNG:** with the default single view this is
  `layer_<n>_compare.png`; with multiple `--views` it is
  `layer_<n>_<view>_compare.png`. Layout: `[PnP] | [OrcaSlicer] | [Coverage
  Diff]` where green = matched extrusion coverage, red = PnP-only, blue =
  Orca-only, with a bitmap-font header strip showing layer indices, Z, ΔZ,
  raw XY shift, IoU %, PnP-only %, and Orca-only %. `isometric_3d` compares
  layers `0..=matched`; `cross_section` compares the vertical slice built up
  to the matched layer (plane defaults to mid of shared bounds; `--slice-x`
  selects the YZ plane, `--slice-y` the XZ plane).
- **Quantitative summary (`compare_summary.json` + `compare_summary.md`):**
  per-role move counts, extruded filament length `ΣΔE` (mm), and volume
  (mm³) for PnP vs Orca with ratios; per-layer/view coverage IoU %,
  PnP-only %, Orca-only %; automatic warning flags when a role's move count
  or volume diverges by `> 2.0×` (including a role present in only one file)
  or when uncovered Orca-only coverage exceeds `5.0%` of the union.

## Related Tools

- `docs/17_agent_debugging.md` and `.agents/skills/debug-pipeline/SKILL.md`:
  timing, DAG, and manifest diagnosis.
- `docs/16_slicer_report.md`: opt-in HTML timing and allocator report; it is
  not a geometry-rendering facility.
- `docs/08_coordinate_system.md`: canonical XY and Z coordinate conventions.
