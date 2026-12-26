# Implementation Plan: orca-feature-gaps_04_wipe-tower-geometry-keys

Ordered steps for implementing [`packet.spec.md`](packet.spec.md). Preconditions: packets [`orca-feature-gaps_20_prime-tower-body-parity`](../orca-feature-gaps_20_prime-tower-body-parity/packet.spec.md) and [`orca-feature-gaps_03_prime-tower-interface-and-ramming`](../orca-feature-gaps_03_prime-tower-interface-and-ramming/packet.spec.md) landed first (reconcile helper names on disk before editing). Capture every `cargo test` run to `target/test-output.log` and confirm `rg 'test result: ok\. [1-9]' target/test-output.log`.

## Step 1: Manifest declarations, padding twin deletion, and schema/bounds guards

1. Edit `modules/core-modules/wipe-tower/wipe-tower.toml`: add the 7 `[config.schema.*]` tables (`wipe_tower_wall_type`, `wipe_tower_cone_angle`, `wipe_tower_rib_width`, `wipe_tower_extra_rib_length`, `wipe_tower_fillet_wall`, `wipe_tower_rotation_angle`, `wipe_tower_extra_flow`) with exact specs from `packet.spec.md` (`vector_scope = "none"`, `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`).
2. Edit `crates/slicer-gcode/src/serialize.rs`: delete `("wipe_tower_rotation_angle", "0")` from `ORCA_CONFIG_PADDING` (S4 canary disjointness). Confirm with `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd`.
3. Extend:
   - `modules/core-modules/wipe-tower/tests/wipe_tower_config_schema_tdd.rs` (AC-1).
   - `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs` (AC-10).
   - `crates/slicer-runtime/tests/contract/config_view_binding_tdd.rs` (AC-N1).
4. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_config_schema_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-scheduler --test scheduler_integration -- config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test contract -- config_view_binding_tdd 2>&1 | tee target/test-output.log`
   - `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`

## Step 2: Wall generators (`rectangle`, `cone`, `rib`) and rib fillet

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Add fields on `WipeTower` for the 7 keys and read them in `WipeTower::from_config`.
   - Implement `wall_loop(z, layer_depth, tower_top_z) -> Vec<(f32, f32)>` using `_20`'s `(tower_width, planned_layer_depth, tower_top_z)` without altering `tower_width` or `plan_tower_depths` (`DIV-1`).
   - `rectangle`: 4 closed footprint corners.
   - `cone`: two symmetric 40-segment arcs (top `ru → lu`, mirrored bottom `ld → rd`) matching `WipeTower2::generate_support_cone_wall`, degenerating to rectangle when `r <= 0.5 * layer_depth + 0.01` or `angle == 0.0` or `z == tower_top_z`.
   - `rib`: two thickened diagonals clamped to `min(layer_depth, tower_width) / 2`, extended by height-tapered `(max(diagonal, diagonal + extra_rib_length) - diagonal) / 2`, unioned analytically with the rectangle.
   - `round_corners`: rib-only tangent arc replacement where `abs(ab.dot(bc)) < abs(cos(30°))` with radius `min(2.0, ab_len / 2.1, bc_len / 2.1)` (`rounding_polygon`).
   - Clip wall loops through `belt_floor.clip_polyline_above_floor` when on a belt without `belt_purge_tower_enabled`.
2. Create standalone `modules/core-modules/wipe-tower/tests/wipe_tower_wall_tdd.rs` covering AC-2, AC-3, AC-4, AC-5, AC-6, and AC-N3.
3. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_wall_tdd 2>&1 | tee target/test-output.log`

## Step 3: Extra purge flow (`effective_width`) and footprint rotation

1. Edit `modules/core-modules/wipe-tower/src/lib.rs`:
   - Compute `effective_width = line_width * (extra_flow / 100.0)` and apply it to scan-line point `width`, pitch, and purge cross-section in both `generate_purge_paths` and `purge_depth_for` (keeping `flow_factor = extra_flow / 100.0` on scan lines and `0.0` on travel).
   - Add `place(p) = origin + R(rotation_angle) · (p - origin)` about `origin = (tower_x, tower_y)` and apply it to every emitted tower point (wall, travel, lead-in, ramming, scan lines, ironing, brim).
   - Update `run_finalization`'s bed-bounds + `bed_exclude_area` validation (code 3) to validate the **placed wall loop vertices** across all tower layers rather than an unrotated axis-aligned rectangle.
2. Add AC-7 tests to `modules/core-modules/wipe-tower/tests/wipe_tower_wall_tdd.rs`, AC-8 tests to `modules/core-modules/wipe-tower/tests/bed_bounds_tdd.rs`, AC-9 tests to `modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs`, and AC-N2 to `modules/core-modules/wipe-tower/tests/finalization_live_tdd.rs`.
3. Update any default-path entity-count assertions affected by canonical default `wipe_tower_wall_type = "rib"` (re-express against the formula; never loosen assertions).
4. Verify:
   - `cargo test -p wipe-tower --test wipe_tower_wall_tdd --test bed_bounds_tdd --test wipe_tower_tdd --test finalization_live_tdd 2>&1 | tee target/test-output.log`

## Step 4: Rebuild guest WASM, regenerate docs, and run gates

1. `cargo xtask build-guests` then `cargo xtask build-guests --check` (must exit `0`).
2. `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`.
3. Append any needed `DEV-###` rows to `docs/DEVIATION_LOG.md` (re-derive next free ID via `rg -o '^\| DEV-[0-9]{3}' docs/DEVIATION_LOG.md | sort -u | tail -1`).
4. Run gates:
   - `cargo build --workspace`
   - `cargo check --workspace --all-targets`
   - `cargo clippy --workspace --all-targets -- -D warnings`
   - `cargo xtask check-literals`
   - `cargo xtask check-fmt`
   - `cargo xtask check-test-quality`

## Step 5: Rule 8 live differential against installed `orca-slicer.exe` (closure gate)

Run at `/swarm` closure using `C:\Program Files\OrcaSlicer\orca-slicer.exe` and presets from `target/orca-vendor` (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Paste command, OrcaSlicer version, synthetic model(s), and port-vs-Orca table into the closure record:

| Case | CLI overrides | Verified parity point |
|---|---|---|
| D1 | `--wipe-tower-wall-type rectangle` | Rectangular wall ring, unaffected by `--wipe-tower-fillet-wall` |
| D2 | `--wipe-tower-wall-type cone --wipe-tower-cone-angle 60` vs `30` vs `0` | Two symmetric arcs scaling with `tan(angle/2) * (top_z - z)`, degenerate at `0` / top layer |
| D3 | `--wipe-tower-wall-type rib --wipe-tower-rib-width 16` vs `8` | Arm half-width doubles; oversized clamps to `min(d, w) / 2` |
| D4 | `--wipe-tower-wall-type rib --wipe-tower-extra-rib-length 20` vs `-50` | Height-tapered extension at `20`; clamped to diagonal at `-50` |
| D5 | `--wipe-tower-wall-type rib --wipe-tower-fillet-wall=0` vs `=1` | Sharp vs rounded arm junctions |
| D6 | `--wipe-tower-rotation-angle 45` | Rotated wall/purge coordinates about `(tower_x, tower_y)` and bed check |
| D7 | `--wipe-tower-extra-flow 200%` vs `100%` | Doubled width/flow, halved line count, conserved purge volume |
