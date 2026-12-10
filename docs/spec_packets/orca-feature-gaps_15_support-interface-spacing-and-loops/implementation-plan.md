# Implementation Plan: orca-feature-gaps_15_support-interface-spacing-and-loops

Order matters: the kernel (Step 1) is pure geometry and testable alone, the wiring (Step 2) makes the key drive it, and the renderer test (Step 3) proves the observable contract. Each step leaves the tree compiling and the default path unchanged until the key is set.

## Step 1: Port `LoopInterfaceProcessor` into an ungated `slicer_core::support_loops` kernel

- Objective: one pure function that turns a top-interface region into a closed contact loop plus the trimmed residual fill area, with no renderer or config dependency.
- Surface:
  - `crates/slicer-core/src/support_loops.rs` (new, ungated — it must compile for `wasm32-unknown-unknown` without `host-algos`, like `support_regularize` and `smooth_outward`):
    - `pub struct ContactLoops { pub loops: Vec<Vec<Point2>>, pub residual: Vec<ExPolygon> }`.
    - `pub fn contact_loops(regions: &[ExPolygon], flow_width_mm: f32, margin_mm: f32) -> ContactLoops`.
    - Internals, in canonical order: `union` the regions and `offset` by `-0.5 * flow_width_mm`; build the 6-point hexagon (`i = 0..6`, exclusive) at `circle_radius = 1.5 * flow_width_mm`; per **expolygon** declare the centre list and the radius-lookup dedupe once at `circle_distance_units - 1` (preserving canonical's `SCALED_EPSILON` 1-unit cushion so truncated `t2`-exit candidates at `cd - 1` are accepted; they outlive the contour loop, so only the first qualifying contour starts at its first vertex) and walk each contour's segments `1..len` (never the closing segment) placing at most one centre per segment — `disc > 0` takes `t = t0` when `t0 <= t1`, else `t2` when `t2 <= 1`, else skips the segment; `disc <= 0` takes `p1`; a reject re-walks the same segment; `difference` the contours by the placed hexagons; split each result into a closed polyline; `intersection` the loops with `offset(regions, margin_mm)`; stitch shared endpoints; `residual = regions − offset(loops, 1.1 * circle_radius)`.
    - Use `slicer_core::polygon_ops::{union_ex, offset, difference, intersection, OffsetJoinType}` and the existing D-P/segment helpers; do not reimplement Clipper entry points.
  - `crates/slicer-core/src/lib.rs`: `pub mod support_loops;` (ungated, beside `support_regularize`).
  - `crates/slicer-core/Cargo.toml`: `[[test]] name = "support_contact_loops_tdd"` with `required-features = ["host-algos"]` (the `polygon_ops` host entry points), matching the `support_interface_regularize_tdd` row.
  - `crates/slicer-core/tests/support_contact_loops_tdd.rs` (new): a doc comment citing `LoopInterfaceProcessor::generate` (`Support/SupportCommon.cpp`) and `SUPPORT_MATERIAL_MARGIN`; the AC-2 square-region shape test (20 × 20 mm region at `[-0.2, 19.8]²` so the inset domain is `[0.0, 19.6]²`: assert the closed loop, the four stamps at `(0,0)`, `(1.8,0)`, `(19.6,0)`, `(19.6,19.6)` ±1 unit, the structural `5..=40` count and pairwise `>= circle_distance - 1` unit separation on the ten-segments-per-edge variant, and the `1.5` mm clip); the AC-N1 narrow-island and empty-inset cases; and a conservation test that `residual` and `offset(loops, 1.1 * r)` do not overlap.
- New contract: `slicer_core::support_loops::contact_loops(regions: &[ExPolygon], flow_width_mm: f32, margin_mm: f32) -> ContactLoops`, `ContactLoops { loops: Vec<Vec<Point2>>, residual: Vec<ExPolygon> }`.
- Fallout: `slicer-core` is a dependency of every guest, so the WASM fingerprints move; the guest rebuild lands in Step 3's verification, not here.
- Verify: `cargo test -p slicer-core --features host-algos --test support_contact_loops_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-2 and AC-N1 pass, and `cargo check -p slicer-core` succeeds without `--features host-algos` (guest-target compile safety).

## Step 2: Declare the key and wire the loop pass into the top-interface branch

- Objective: `support_interface_loop_pattern = true` changes the emitted top interface; `false` leaves it byte-identical.
- Surface:
  - `modules/core-modules/traditional-support/traditional-support.toml`: `[config.schema.support_interface_loop_pattern]` — `type = "bool"`, `default = false`, `display = "Loop Pattern Interface"` (canonical label "Loop pattern interface", title-cased like every sibling row), `group = "Support"` (place it after `support_bottom_interface_spacing`).
  - `modules/core-modules/traditional-support/src/lib.rs`: `TraditionalSupport::from_config` gains `let interface_loop_pattern = config.require_bool("support_interface_loop_pattern")?;` and the field; `pitches_mm` already returns `interface_width_mm`, which is the kernel's `flow_width_mm`.
  - `TraditionalSupport::run_support`: inside the existing `for (role, regions) in rendered.iter()` loop, handle `SupportPlanRole::TopInterface` before the per-`expoly` fill when `self.interface_loop_pattern && !off_grid`: call `slicer_core::support_loops::contact_loops(regions, interface_width_mm, SUPPORT_MATERIAL_MARGIN_MM)` once for the whole role, where `SUPPORT_MATERIAL_MARGIN_MM: f32 = 1.5` is a new private constant in `traditional-support/src/lib.rs` carrying canonical's `#define SUPPORT_MATERIAL_MARGIN 1.5` (`Support/SupportCommon.cpp`) (canonical unions all top-contact polygons of the layer), push each loop as one `ExtrusionPath3D` with `role = ExtrusionRole::SupportInterface`, width `interface_width_mm`, `print_z_mm`, `speed_factor = 1.0` through `output.push_interface_path(path, true)`, then run the existing fill over `ContactLoops::residual` instead of `regions`. Keep the `false` and off-grid paths on the current code verbatim.
  - `modules/core-modules/traditional-support/tests/support_contact_loops_tdd.rs` (new): the renderer-level assertions (AC-1's declared-and-required key, AC-3's trimmed fill, AC-4's `interface_paths()` flag, AC-N3's role exclusivity). Build the fixture the way `tests/traditional_support_tdd.rs` already does: its own `make_config`-style `config_with(&[(&str, ConfigValue)])` pair list, `slicer_sdk::test_prelude::{square_polygon, SliceRegionViewBuilder}`, its local `paint_with_plan_at`, then `TraditionalSupport::from_config(&config)` — seed `support_interface_loop_pattern` explicitly in the pair list. Do **not** try to reuse `seeded_fields()`/`seeded_config()`: they live in a private `#[cfg(test)] mod tests` in `traditional-support/src/lib.rs`, are not `pub`, and are unreachable from a `tests/` target; only their *pattern* (a typed pair list at manifest defaults) transfers.
- Fallout: `traditional-support`'s manifest is a guest-fingerprint input, so every guest rebuilds once. The crate's private `#[cfg(test)]` fixture module (`seeded_fields`/`seeded_config`, `src/lib.rs`) gains the new key at its manifest default, and `tests/traditional_support_tdd.rs`'s `make_config` pair list gains `support_interface_loop_pattern` at `false` (its `require_bool` read fails otherwise). No public struct literal of `TraditionalSupport` exists — tests construct it through `TraditionalSupport::from_config`.
- Verify: `cargo test -p traditional-support --test support_contact_loops_tdd 2>&1 | tee target/test-output.log`; `cargo test -p traditional-support --test traditional_support_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1, AC-3, AC-4, AC-N2 and AC-N3 pass.

## Step 3: Docs, generated tables and closure evidence

- Objective: the key is documented, the generated reference carries it, and the Rule 8 differential is recorded.
- Surface:
  - `docs/03_wit_and_manifest.md` § Support-family claims — the renderer-owns-loops sentence.
  - `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`.
  - The Rule 8 differential in the ticket Answer.
- Verify: `cargo xtask gen-config-docs --check`; `rg -q 'support_interface_loop_pattern' docs/03_wit_and_manifest.md`; `cargo xtask build-guests --check` exits 0 (rebuild with `cargo xtask build-guests` first if stale).
- Done when: all three checks pass and the differential table is pasted into the ticket.
