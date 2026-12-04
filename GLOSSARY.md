# Pinch 'n Print (PNP)

A modular 3D-printing slicer whose pipeline runs as WASM modules. This glossary
holds the project's own vocabulary as it crystallises.

## Language

**Matched settings**:
Two compared arms computing the same print job — identical resolved values on every setting that changes emitted geometry.
_Avoid_: fair settings, same config

**Asymmetry**:
A divergence between two compared arms on a job-affecting setting; closed by shared authored values or a canonical port rather than disclosed.
_Avoid_: mismatch, unfairness

**Canonical**:
The pinned OrcaSlicer reference implementation that parity work is ported from and judged against.
_Avoid_: upstream (ambiguous)

**Slice plane**:
The Z at which a layer's cross-section is sampled. Both arms sample at the layer midpoint (`0.5 × (lo + hi)`, canonical `compute_slice_z`); `GlobalLayer.z` is the print **top**, and the sample plane is `z − 0.5 × effective_layer_height`.
_Avoid_: layer Z (ambiguous: the print top is not the sample plane)

**Cell**:
One entry of the slice-performance benchmark matrix (fixture × wall generator × supports), measured on both arms.
_Avoid_: case, scenario

**Arm**:
One of the engines compared in a matched run (PnP or OrcaSlicer).
_Avoid_: side, tool

**Anchor**:
The boundary a brim ring and skirt hull are generated from: the object's layer-0 cross-section, approximated from the outer-wall path plus half its wall width.
_Avoid_: outline, silhouette, footprint (ambiguous: the raw filled region is also a footprint)

**Skirt hull input**:
The points the skirt's convex-hull envelope is built from: each layer's outline up to `skirt_height` (outer-wall path plus half its width) and the **brim area's outer contour** (canonical `m_objectBrimAreasByInstance[...]` `area.contour.points`) — never the emitted brim beads' centreline, which sits half a flow spacing inside it.
_Avoid_: brim footprint, brim outline (both name the filled region, not the hull input)

**CPU integrity guard**:
The cross-engine Destination check verifying that a wall-clock win reflects unstarved, output-valid computation (tight process CPU and unstarved `cpu/wall` ratio), paired with disclosing the PnP/Orca CPU ratio beside every cell as a separate efficiency metric.
_Avoid_: cross-engine CPU corroboration, CPU parity

**Candidate CPU corroboration**:
The within-PnP A/B gate check verifying that a candidate's process CPU supports (or does not contradict) its paired wall-clock gain against baseline on the same engine.
_Avoid_: CPU integrity guard

**Binding arm**:
The PnP build arm whose median wall clock decides Destination cell closure — currently the production default (`pnp-ordinary`), with non-default arms (`pnp-accelerated`) measured and disclosed alongside it.
_Avoid_: qualifying arm, primary arm

**Provisional cell win**:
A mid-map Destination cell win on the binding arm (quiet `n=3` strict separation with zero starvation at `ratio <= 0.85x`, or `>= 4` retained unstarved runs with strict separation for close cells), carried in the running tally pending re-verification on the final single-HEAD `n>=4` 8-of-8 closing board.
_Avoid_: permanent win, locked cell

**Tool**:
A logical material/filament slot in a print job, carrying per-material settings (temperatures, flow, shrinkage, ramming, retraction overrides) and mapped to a physical extruder via the filament map.
_Avoid_: extruder (a physical toolhead), arm (a benchmarked engine)

**Extruder**:
A physical toolhead/nozzle on the printer, carrying hardware geometry and capability settings (nozzle diameter, XY offset, printable area/height, nozzle type/volume, layer-height envelope) shared by every tool routed through it.
_Avoid_: tool (a filament slot), filament

**Filament map**:
The assignment mapping each logical tool (filament slot) to the physical extruder that prints it; single-extruder printers map every tool to extruder 0, while multi-extruder printers default 1:1 or follow an explicit mapping.
_Avoid_: tool map (ambiguous with physical G-code T-number remapping)

**Slice transform**:
A whole-print geometric modification applied to sliced cross-sections immediately after slicing and before overhang, bridge, shell, paint, and support analysis (such as conical overhangs, XY/elephant-foot compensation, and polyholes).
_Avoid_: prepass slice builtin, early slice post-process

**Slice post-process**:
A whole-print geometric modification applied to annotated and segmented slices as the final step before per-layer perimeter generation (such as interlocking beams and non-planar Z deformation).
_Avoid_: final slice post-process, late slice post-process, Tier-2 slice post-process

**Uncompensated reference footprint**:
The layer cross-section preserved without elephant-foot inward shrink (while retaining conical-overhang, XY-compensation, and polyhole geometry) so overhang, bridge, shell, and support analyses on the layer above do not misclassify an elephant-foot lip as an unsupported overhang.
_Avoid_: raw slice, original footprint
