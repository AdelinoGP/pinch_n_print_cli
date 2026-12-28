# Visual Debugger v2 — Specification

**Status:** Approved (Grilling Session 2026-12-28)
**Scope:** Two coordinated tracks executed in one sprint right after the current visual-fix wave + Packet 64 land (before geometry packets `_30`, `_31`, `_45`, `_52`, `_55`):
1. **Track A — Rust `pnp-cli visual-debug` (Pure Rust, headless, zero browser deps, 100% backwards-compatible)**
2. **Track B — `pnp-web` Interactive External `.gcode` & Side-by-Side 3D Comparison Viewer**

---

## 1. Goals & Audience

- **Agent pre-handoff self-QA:** Every geometry-heavy packet and visual bugfix runs `pnp-cli visual-debug compare` (and `isometric_3d` / `cross_section` for 3D features), inspects the rendered PNGs via multimodal vision + quantitative parity metrics, and fixes visual regressions *before* committing or handing `.gcode` to human review.
- **Fast human visual review:** High-fidelity shaded PNGs (2D top-down, XZ/YZ cross-sections, 3D isometric cutaways, 3-panel PnP-vs-Orca diffs) plus interactive drag-and-drop side-by-side 3D inspection in `pnp-web` without needing to open OrcaSlicer manually for every artifact.

---

## 2. Track A — Rust `pnp-cli visual-debug`

All existing modes (`filament_lines`, `filled_areas`, diagnostic overlays) remain **100% backwards-compatible** so existing golden/contract tests stay green without churn.

### 2.1 `shaded_beads` Mode (2D / 2.5D Top-Down)
- **Canvas & Palette:** Dark slate background (`#1e222a`), OrcaSlicer-familiar semantic role colors (Outer wall orange, Inner wall yellow, Top solid red, Bottom solid crimson/dark red, Internal solid purple, Sparse infill dark red/maroon, Gap fill white/bright cyan, Ironing salmon/tan, Support green/teal, Brim/Skirt blue, Custom roles via FNV-1a palette).
- **Cylindrical Capsule Shading:** Each extruded segment is rasterized as a rounded capsule with normal-based lighting across its cross-section (bright specular/diffuse ridge along centerline, darker edges) so individual adjacent beads, overlaps, and sub-millimeter gaps pop out immediately.
- **True `ΔE`-Derived Bead Width:**
  - Parse filament diameter from G-code config/comments (default `1.75 mm`) and layer height `h` from `;Z:` deltas (or `;HEIGHT:` / `--layer-height`).
  - For each extruding move of XY length `L > 0` and extrusion `ΔE > 0`: compute volumetric cross-section `A = ΔE * π * (d/2)^2 / L`, then derive bead width `w = A / h + h * (1 - π/4)` (clamped to sane bounds `[0.08, 4.0] mm`), falling back to `gcode_line_width_mm` only when `ΔE == 0` or `h <= 0`.
- **Optional Ghosted Previous Layer (`--ghost-prev-layer`):** Renders `layer - 1` underneath at low opacity/desaturated tint so coverage gaps, overhangs, bridges, and wall-vs-ironing alignment are immediately visible.

### 2.2 `cross_section` Mode (XZ / YZ Vertical Slice)
- **CLI / Request:** `--view cross-section-xz --slice-y <mm|mid>` or `--view cross-section-yz --slice-x <mm|mid>` (plus `--slab-thickness <mm>`, default `0.5 mm`).
- **Rendering:** Intersects/projects all extruded segments within `|coord - plane| <= slab_thickness / 2` onto `(X, Z)` or `(Y, Z)` as shaded rounded-rectangle cross-sections of width `w` and height `h`.
- **Target Use Cases:** ZAA dome contouring, elephant-foot compensation, counterbore hole overhangs, layer-height transitions, and bridge sag.

### 2.3 `isometric_3d` Mode (Software Z-Buffered 3D Shaded Capsules)
- **Zero-dependency Rust software renderer** with floating-point Z-buffer (`Vec<f32>`).
- **Camera Presets (`--camera`):**
  - `iso-ne` (default: 45° azimuth, 35.264° elevation)
  - `iso-nw` (135° azimuth, 35.264° elevation)
  - `front` (0° azimuth, 10° elevation)
  - `side` (90° azimuth, 10° elevation)
- **Cutaway & Z-Scale:**
  - `--max-layer N` (default: all layers): renders layers `0..=N` so interior infill, counterbore decks, and narrow-solid cores can be inspected in 3D just like OrcaSlicer's layer slider.
  - `--z-scale <f32>` (default `1.0`): optional vertical exaggeration (e.g. `2.0–4.0`) for inspecting subtle ZAA contouring or spiral-vase Z-ramps.
- **Shading:** Directional lighting + subtle height/depth ambient occlusion + rounded capsule Z-depth profile so stacked layers read as crisp 3D beads.

### 2.4 `color_by` Palettes & Toggles (Shared Across `shaded_beads`, `cross_section`, `isometric_3d`)
- `--color-by role` (default): Orca-style semantic role colors.
- `--color-by speed`: Feedrate `F` (mm/s) perceptually uniform heatmap (blue → cyan → green → yellow → red) with legend bar (ideal for Packets 35/36/37/38 & pressure equalizer).
- `--color-by width`: `ΔE`-derived bead width heatmap with legend bar (ideal for Arachne, narrow-solid, gap-fill).
- `--color-by tool`: Extruder/tool index palette (`T0`, `T1`, …) for multi-material / wipe-tower / MMU.
- `--show-travels`: Optional faint cyan/gray travel-move overlay (`G0` / non-extruding `G1`).

### 2.5 `compare` Mode (First-Class Rule 8 PnP-vs-OrcaSlicer Visual Diff)
- **Inputs:** `pnp-cli visual-debug compare --pnp <pnp.gcode> --ref <orca.gcode> --out <dir> [--layers ...] [--align-by-index] [--views shaded_beads,isometric_3d,cross_section]`
- **Alignment:**
  - **Z / Layer alignment:** Nearest `Z` (mm) by default (reports ΔZ per matched layer), with `--align-by-index` override.
  - **XY alignment:** Aligns by shared XY bounding-box centroid (so bed-centering differences never create false red/blue shifts), while **explicitly reporting raw `(ΔX, ΔY)` shift in mm** in the summary and panel header.
- **3-Panel Composite PNG (`layer_<n>_compare.png`):**
  - **Left panel:** PnP (`shaded_beads`, matched viewport)
  - **Center panel:** OrcaSlicer reference (`shaded_beads`, identical viewport)
  - **Right panel:** **Coverage / Role Diff** — Green = matched extruded coverage, Red = PnP-only extrusion (e.g. excessive gap fill or diagonal stitches), Blue = Orca-only missing coverage (e.g. perimeter gap or un-ironed wall).
  - Compact header strip showing layer index, Z, raw XY shift, and headline coverage IoU %.
- **Quantitative Parity Summary (`compare_summary.json` + `compare_summary.md`):**
  - Per-role move counts (PnP vs Orca + ratio)
  - Per-role extruded filament length `ΣΔE` & volume `mm³` (PnP vs Orca + ratio)
  - Per-layer coverage IoU %, PnP-only %, Orca-only % (uncovered gap %)
  - Automatic **warning flags** when a role's move count or volume diverges by `> 2.0×` (or when uncovered-gap % exceeds threshold), catching bugs like Packet 63's 7,133 gap-fill moves automatically.

---

## 3. Track B — `pnp-web` Interactive External `.gcode` & Side-by-Side Comparison

- **External `.gcode` Dropzone / File Picker:** Load any local `.gcode` file (e.g. from `D:\slicerProject\review_artifacts\gcode\`) directly into the Three.js WebGPU/WebGL2 viewport without running a live WASM slice.
- **Side-by-Side Compare View:** Optional split-screen mode loading two `.gcode` files (PnP on left, OrcaSlicer reference on right) with:
  - **Synchronized orbit/pan/zoom camera**
  - **Synchronized layer-cutaway slider** (aligned by nearest Z or layer index)
  - **`color_by` selector** (`role`, `speed`, `width`, `tool`) + travel toggle
  - **Inline parity badge / role-count diff drawer** matching Track A's metrics.

---

## 4. Agent Workflow Integration

Update delegation / Rule 8 guidelines so every geometry-heavy packet and visual fix:
1. Runs `pnp-cli visual-debug compare` against OrcaSlicer 2.5.1 (plus `isometric_3d` / `cross_section` for 3D features).
2. Inspects the generated 3-panel PNG(s) with `read_file` and checks `compare_summary.md` for >2× role-count/volume warnings or visible coverage gaps.
3. Fixes any visual/parity defect before committing, and links both the `.gcode` and comparison PNGs in the final handoff.
