# Pinch 'n Print — Config Keys Reference

**What this covers:** the catalog of config keys the host binary and core modules
recognise — their types, defaults, and which module or host struct registers
each.

**Who it's for:** anyone setting a config value, adding a config key, or tracking
where a default lives.

**Prerequisites:** `03_wit_and_manifest.md` for the manifest schema rules that
govern how a module declares a key.

This file is the canonical catalog of config keys recognised by the host
binary, core modules, and the resolved-config pipeline. For the manifest
**schema rules** (table format, valid types, validation expressions) see
`03_wit_and_manifest.md`. For namespaced override conventions
(`object_config:`, `paint_config:`) see also `02_ir_schemas.md`
§"Config Key Namespaces".

> **Generated, not hand-maintained.** The three tables below marked _(generated)_
> are produced by `cargo xtask gen-config-docs` from the authoritative sources —
> module `[config.schema]` manifests and `docs/config/host-keys.toml` (itself
> locked to the live code defaults — `FeedrateConfig::default()`,
> `ResolvedConfig::default()`, and named `DEFAULT_*` constants — by the
> `host_keys_doc_lock_tdd` slicer-runtime test (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`)). Do not edit them by hand;
> CI fails (`gen-config-docs --check`) if they drift. The hand-written sections
> further down add per-domain prose (units, macros, semantics).

Each entry below lists:

- **Key** — runtime string used in `ConfigView::get_*` and CLI flat-key form.
- **Type** — `bool` / `int` / `float` / `string` / `enum`. See
  `docs/03_wit_and_manifest.md` "Config Field Types Reference".
- **Default** — value when the user does not set the key.
- **Range / values** — clamp bounds or accepted enum strings.
- **Packet** — packet that introduced the key.
- **Module(s)** — primary consumer(s). `[host]` means consumed by a host
  built-in (e.g. `DefaultGCodeEmitter`).
- **Source-of-truth** — module-owned keys live in the module's manifest TOML
  (`modules/core-modules/<name>/<name>.toml`); host-registered keys live in the
  consumer struct under `crates/slicer-runtime/src/` (e.g.
  `feedrate.rs::FeedrateConfig`) and are mirrored into
  `docs/config/host-keys.toml`. There is no single `config_schema.rs` file.

---

## Module-owned config keys (generated)

Every `[config.schema]` key across `modules/core-modules/*/<name>.toml`. The
per-domain sections lower in this file add prose for these same keys; this table
is the authoritative catalog of their defaults and ranges.

<!-- BEGIN GENERATED: module-config-keys (cargo xtask gen-config-docs) -->
| Key | Type | Default | Range | Base key | Module |
|---|---|---|---|---|---|
| `align_infill_direction_to_model` | bool | `—` | — | — | `alignedrectilinear-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `alignedrectilinear-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `alignedrectilinear-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `alignedrectilinear-infill` |
| `model_rotation_deg` | float | `—` | — | — | `alignedrectilinear-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `alignedrectilinear-infill` |
| `solid_infill_direction` | float | `45.0` | [0.0, 360.0] | — | `alignedrectilinear-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `alignedrectilinear-infill` |
| `alternate_extra_wall` | bool | `false` | — | — | `arachne-perimeters` |
| `bridge_flow` | float | `1.0` | >= 0.0 | — | `arachne-perimeters` |
| `bridge_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `arachne-perimeters` |
| `detect_overhang_wall` | bool | `true` | — | — | `arachne-perimeters` |
| `detect_thin_wall` | bool | `false` | — | — | `arachne-perimeters` |
| `enable_arc_fitting` | bool | `—` | — | — | `arachne-perimeters` |
| `enable_overhang_bridge_fan` | bool | `true` | — | — | `arachne-perimeters` |
| `enable_overhang_speed` | bool | `true` | — | — | `arachne-perimeters` |
| `extra_perimeters` | int | `0` | [0.0, 10.0] | — | `arachne-perimeters` |
| `extra_perimeters_on_overhangs` | bool | `false` | — | — | `arachne-perimeters` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `arachne-perimeters` |
| `initial_layer_min_bead_width` | float | `3400` | >= 0.0 | — | `arachne-perimeters` |
| `inner_wall_line_width` | float_or_percent | `0` | [0.0, 2.0] | base `nozzle_diameter` | `arachne-perimeters` |
| `layer_height` | float | `0.2` | [0.01, 1.0] | — | `arachne-perimeters` |
| `line_width` | float | `0` | [0.0, 2.0] | — | `arachne-perimeters` |
| `max_bead_count` | int | `0` | >= 0.0 | — | `arachne-perimeters` |
| `min_bead_width` | percent | `"85%"` | >= 0.0 | — | `arachne-perimeters` |
| `min_central_distance` | float | `0` | >= 0.0 | — | `arachne-perimeters` |
| `min_feature_size` | percent | `"25%"` | >= 0.0 | — | `arachne-perimeters` |
| `min_length_factor` | float | `0.5` | [0.0, 2.0] | — | `arachne-perimeters` |
| `min_width` | float | `4000` | >= 0.0 | — | `arachne-perimeters` |
| `min_width_top_surface` | float_or_percent | `"0.0"` | >= 0.0 | — | `arachne-perimeters` |
| `nozzle_diameter` | float | `0.4` | >= 0.01 | — | `arachne-perimeters` |
| `only_one_wall_first_layer` | bool | `false` | — | — | `arachne-perimeters` |
| `only_one_wall_top` | bool | `false` | — | — | `arachne-perimeters` |
| `outer_wall_line_width` | float_or_percent | `0` | [0.0, 2.0] | base `nozzle_diameter` | `arachne-perimeters` |
| `outer_wall_offset` | float | `0` | >= 0.0 | — | `arachne-perimeters` |
| `overhang_1_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `arachne-perimeters` |
| `overhang_2_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `arachne-perimeters` |
| `overhang_3_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `arachne-perimeters` |
| `overhang_4_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `arachne-perimeters` |
| `overhang_fan_threshold` | enum | `"95%"` | — (values: 0%|10%|25%|50%|75%|95%) | — | `arachne-perimeters` |
| `overhang_flow_ratio` | float | `—` | — | — | `arachne-perimeters` |
| `overhang_reverse` | bool | `false` | — | — | `arachne-perimeters` |
| `overhang_reverse_internal_only` | bool | `false` | — | — | `arachne-perimeters` |
| `overhang_reverse_threshold` | float_or_percent | `"50%"` | [0.0, 20.0] | — | `arachne-perimeters` |
| `precise_outer_wall` | bool | `false` | — | — | `arachne-perimeters` |
| `resolution` | float | `0.01` | >= 0.0 | — | `arachne-perimeters` |
| `seam_candidate_angle_threshold_deg` | float | `30.0` | [0.0, 180.0] | — | `arachne-perimeters` |
| `set_other_flow_ratios` | bool | `—` | — | — | `arachne-perimeters` |
| `sparse_infill_density` | float | `20.0` | [0.0, 100.0] | — | `arachne-perimeters` |
| `spiral_mode` | bool | `—` | — | — | `arachne-perimeters` |
| `support_raft_layers` | int | `0` | [0.0, 20.0] | — | `arachne-perimeters` |
| `thick_bridges` | bool | `false` | — | — | `arachne-perimeters` |
| `top_shell_layers` | int | `—` | — | — | `arachne-perimeters` |
| `top_surface_expansion` | float | `—` | — | — | `arachne-perimeters` |
| `wall_direction` | string | `"counter_clockwise"` | — | — | `arachne-perimeters` |
| `wall_distribution_count` | int | `1` | >= 1.0 | — | `arachne-perimeters` |
| `wall_loops` | int | `2` | >= 1.0 | — | `arachne-perimeters` |
| `wall_maximum_deviation` | float | `0.005` | [0.0001, 1.0] | — | `arachne-perimeters` |
| `wall_maximum_resolution` | float | `0.05` | [0.001, 10.0] | — | `arachne-perimeters` |
| `wall_sequence` | string | `"InnerOuter"` | — | — | `arachne-perimeters` |
| `wall_transition_angle` | float | `10.0` | [0.0, 180.0] | — | `arachne-perimeters` |
| `wall_transition_filter_deviation` | float | `1000` | >= 0.0 | — | `arachne-perimeters` |
| `wall_transition_length` | percent | `"100%"` | >= 0.0 | — | `arachne-perimeters` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `archimedean-chords-infill` |
| `bottom_surface_fill_order` | enum | `"default"` | — (values: default|outward|inward) | — | `archimedean-chords-infill` |
| `calib_flowrate_topinfill_special_order` | bool | `false` | — | — | `archimedean-chords-infill` |
| `center_of_surface_pattern` | enum | `"each_surface"` | — (values: each_surface|each_model|each_assembly) | — | `archimedean-chords-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `archimedean-chords-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `archimedean-chords-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `archimedean-chords-infill` |
| `model_rotation_deg` | float | `—` | — | — | `archimedean-chords-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `archimedean-chords-infill` |
| `resolution` | float | `0.01` | >= 0.0 | — | `archimedean-chords-infill` |
| `solid_infill_direction` | float | `45.0` | [0.0, 360.0] | — | `archimedean-chords-infill` |
| `top_surface_fill_order` | enum | `"default"` | — (values: default|outward|inward) | — | `archimedean-chords-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `archimedean-chords-infill` |
| `fuzzy_skin` | enum | `"disabled_fuzzy"` | — (values: none|external|hole|all|allwalls|disabled_fuzzy) | — | `billow-fuzzy-skin` |
| `fuzzy_skin_first_layer` | bool | `false` | — | — | `billow-fuzzy-skin` |
| `fuzzy_skin_mode` | enum | `"displacement"` | — (values: displacement|extrusion|combined) | — | `billow-fuzzy-skin` |
| `fuzzy_skin_octaves` | int | `4` | [1.0, 10.0] | — | `billow-fuzzy-skin` |
| `fuzzy_skin_persistence` | float | `0.5` | [0.01, 1.0] | — | `billow-fuzzy-skin` |
| `fuzzy_skin_point_distance` | float | `0.3` | [0.01, 5.0] | — | `billow-fuzzy-skin` |
| `fuzzy_skin_scale` | float | `1.0` | [0.1, 500.0] | — | `billow-fuzzy-skin` |
| `fuzzy_skin_thickness` | float | `0.2` | [0.0, 2.0] | — | `billow-fuzzy-skin` |
| `alternate_extra_wall` | bool | `false` | — | — | `classic-perimeters` |
| `bridge_flow` | float | `1.0` | >= 0.0 | — | `classic-perimeters` |
| `bridge_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `classic-perimeters` |
| `detect_overhang_wall` | bool | `true` | — | — | `classic-perimeters` |
| `detect_thin_wall` | bool | `false` | — | — | `classic-perimeters` |
| `enable_arc_fitting` | bool | `—` | — | — | `classic-perimeters` |
| `enable_overhang_bridge_fan` | bool | `true` | — | — | `classic-perimeters` |
| `enable_overhang_speed` | bool | `true` | — | — | `classic-perimeters` |
| `extra_perimeters` | int | `0` | [0.0, 10.0] | — | `classic-perimeters` |
| `extra_perimeters_on_overhangs` | bool | `false` | — | — | `classic-perimeters` |
| `filter_out_gap_fill` | float | `0.5` | [0.0, 5.0] | — | `classic-perimeters` |
| `gap_fill_medial_axis_on_painted` | bool | `false` | — | — | `classic-perimeters` |
| `gap_infill_speed` | float | `30.0` | >= 0.0 | — | `classic-perimeters` |
| `infill_wall_overlap` | percent | `"15%"` | — | — | `classic-perimeters` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `classic-perimeters` |
| `inner_wall_line_width` | float_or_percent | `0` | [0.0, 2.0] | base `nozzle_diameter` | `classic-perimeters` |
| `inner_wall_speed` | float | `60.0` | >= 0.0 | — | `classic-perimeters` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `classic-perimeters` |
| `line_width` | float | `0` | [0.0, 2.0] | — | `classic-perimeters` |
| `min_width_top_surface` | float_or_percent | `"0.0"` | >= 0.0 | — | `classic-perimeters` |
| `narrow_loop_length_threshold_mm` | float | `10.0` | [0.0, 1000.0] | — | `classic-perimeters` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `classic-perimeters` |
| `only_one_wall_first_layer` | bool | `false` | — | — | `classic-perimeters` |
| `only_one_wall_top` | bool | `false` | — | — | `classic-perimeters` |
| `outer_wall_line_width` | float_or_percent | `0` | [0.0, 2.0] | base `nozzle_diameter` | `classic-perimeters` |
| `outer_wall_speed` | float | `60.0` | >= 0.0 | — | `classic-perimeters` |
| `overhang_1_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `classic-perimeters` |
| `overhang_2_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `classic-perimeters` |
| `overhang_3_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `classic-perimeters` |
| `overhang_4_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `classic-perimeters` |
| `overhang_fan_threshold` | enum | `"95%"` | — (values: 0%|10%|25%|50%|75%|95%) | — | `classic-perimeters` |
| `overhang_flow_ratio` | float | `—` | — | — | `classic-perimeters` |
| `overhang_reverse` | bool | `false` | — | — | `classic-perimeters` |
| `overhang_reverse_internal_only` | bool | `false` | — | — | `classic-perimeters` |
| `overhang_reverse_threshold` | float_or_percent | `"50%"` | [0.0, 20.0] | — | `classic-perimeters` |
| `perimeter_arc_tolerance` | float | `0.0125` | [0.0, 1.0] | — | `classic-perimeters` |
| `precise_outer_wall` | bool | `false` | — | — | `classic-perimeters` |
| `resolution` | float | `0.01` | >= 0.0 | — | `classic-perimeters` |
| `seam_candidate_angle_threshold_deg` | float | `30.0` | [0.0, 180.0] | — | `classic-perimeters` |
| `set_other_flow_ratios` | bool | `—` | — | — | `classic-perimeters` |
| `slice_has_paint` | bool | `false` | — | — | `classic-perimeters` |
| `small_perimeter_threshold` | float | `0.0` | [0.0, 10.0] | — | `classic-perimeters` |
| `smaller_perimeter_line_width` | float | `0.25` | [0.05, 2.0] | — | `classic-perimeters` |
| `sparse_infill_density` | float | `20.0` | [0.0, 100.0] | — | `classic-perimeters` |
| `spiral_mode` | bool | `—` | — | — | `classic-perimeters` |
| `support_raft_layers` | int | `0` | [0.0, 20.0] | — | `classic-perimeters` |
| `thick_bridges` | bool | `false` | — | — | `classic-perimeters` |
| `top_bottom_infill_wall_overlap` | percent | `"25%"` | — | — | `classic-perimeters` |
| `top_shell_layers` | int | `—` | — | — | `classic-perimeters` |
| `top_surface_expansion` | float | `—` | — | — | `classic-perimeters` |
| `wall_loops` | int | `2` | [1.0, 10.0] | — | `classic-perimeters` |
| `wall_sequence` | string | `"InnerOuter"` | — | — | `classic-perimeters` |
| `bottom_surface_fill_order` | enum | `"default"` | — (values: default|outward|inward) | — | `concentric-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `concentric-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `concentric-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `concentric-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `concentric-infill` |
| `seam_gap` | float_or_percent | `—` | >= 0.0 | base `nozzle_diameter` | `concentric-infill` |
| `top_surface_fill_order` | enum | `"default"` | — (values: default|outward|inward) | — | `concentric-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `concentric-infill` |
| `make_overhang_printable` | bool | `false` | — | — | `conical-overhang` |
| `make_overhang_printable_angle` | float | `55.0` | — | — | `conical-overhang` |
| `make_overhang_printable_hole_size` | float | `0.0` | — | — | `conical-overhang` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `crosshatch-infill` |
| `fill_multiline` | int | `1` | [1.0, 10.0] | — | `crosshatch-infill` |
| `infill_direction` | float | `—` | [0.0, 360.0] | — | `crosshatch-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `crosshatch-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `crosshatch-infill` |
| `model_rotation_deg` | float | `—` | — | — | `crosshatch-infill` |
| `nozzle_diameter` | float | `—` | [0.1, 2.0] | — | `crosshatch-infill` |
| `resolution` | float | `0.01` | >= 0.0 | — | `crosshatch-infill` |
| `sparse_infill_density` | float | `—` | [0.0, 100.0] | — | `crosshatch-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `crosshatch-infill` |
| `sparse_infill_smooth_factor` | percent | `"0%"` | [0.0, 100.0] | — | `crosshatch-infill` |
| `fan_kickstart` | float | `0.0` | >= 0.0 | — | `fan-mover` |
| `fan_speedup_overhangs` | bool | `true` | — | — | `fan-mover` |
| `fan_speedup_time` | float | `0.0` | — | — | `fan-mover` |
| `part_cooling_fan_min_pwm` | int | `0` | [0.0, 100.0] | — | `fan-mover` |
| `fuzzy_skin` | enum | `"disabled_fuzzy"` | — (values: none|external|hole|all|allwalls|disabled_fuzzy) | — | `fuzzy-skin` |
| `fuzzy_skin_first_layer` | bool | `false` | — | — | `fuzzy-skin` |
| `fuzzy_skin_mode` | enum | `"displacement"` | — (values: displacement|extrusion|combined) | — | `fuzzy-skin` |
| `fuzzy_skin_point_distance` | float | `0.3` | [0.01, 5.0] | — | `fuzzy-skin` |
| `fuzzy_skin_thickness` | float | `0.2` | [0.0, 2.0] | — | `fuzzy-skin` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `gyroid-infill` |
| `bridge_density` | percent | `"100%"` | [10.0, 125.0] | — | `gyroid-infill` |
| `bridge_flow` | float | `1.0` | >= 0.0 | — | `gyroid-infill` |
| `bridge_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `gyroid-infill` |
| `detect_narrow_internal_solid_infill` | bool | `true` | — | — | `gyroid-infill` |
| `fill_multiline` | int | `1` | [1.0, 10.0] | — | `gyroid-infill` |
| `infill_direction` | float | `45.0` | [0.0, 360.0] | — | `gyroid-infill` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `gyroid-infill` |
| `internal_bridge_density` | percent | `"100%"` | [10.0, 125.0] | — | `gyroid-infill` |
| `internal_bridge_flow` | float | `1.0` | >= 0.0 | — | `gyroid-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `gyroid-infill` |
| `line_width` | float | `0` | [0.0, 2.0] | — | `gyroid-infill` |
| `model_rotation_deg` | float | `—` | — | — | `gyroid-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `gyroid-infill` |
| `seam_gap` | float_or_percent | `"10%"` | >= 0.0 | base `nozzle_diameter` | `gyroid-infill` |
| `sparse_infill_density` | float | `20.0` | [0.0, 100.0] | — | `gyroid-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `gyroid-infill` |
| `sparse_infill_speed` | float | `100.0` | >= 1.0 | — | `gyroid-infill` |
| `thick_bridges` | bool | `false` | — | — | `gyroid-infill` |
| `thick_internal_bridges` | bool | `true` | — | — | `gyroid-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `gyroid-infill` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `hilbert-curve-infill` |
| `calib_flowrate_topinfill_special_order` | bool | `false` | — | — | `hilbert-curve-infill` |
| `center_of_surface_pattern` | enum | `"each_surface"` | — (values: each_surface|each_model|each_assembly) | — | `hilbert-curve-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `hilbert-curve-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `hilbert-curve-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `hilbert-curve-infill` |
| `model_rotation_deg` | float | `—` | — | — | `hilbert-curve-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `hilbert-curve-infill` |
| `resolution` | float | `0.01` | >= 0.0 | — | `hilbert-curve-infill` |
| `solid_infill_direction` | float | `45.0` | [0.0, 360.0] | — | `hilbert-curve-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `hilbert-curve-infill` |
| `filter_out_gap_fill` | float | `0.5` | [0.0, 5.0] | — | `infill-gap-fill` |
| `gap_fill_target` | enum | `"nowhere"` | — (values: everywhere|topbottom|nowhere) | — | `infill-gap-fill` |
| `infill_overlap` | float | `0.45` | [0.0, 1.0] | — | `infill-gap-fill` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `infill-gap-fill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `infill-gap-fill` |
| `line_width` | float | `0` | [0.0, 2.0] | — | `infill-gap-fill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `infill-gap-fill` |
| `fill_multiline` | int | `1` | [1.0, 10.0] | — | `infill-linker` |
| `infill_anchor` | float_or_percent | `"400%"` | [0.0, 1000.0] | — | `infill-linker` |
| `infill_anchor_max` | float_or_percent | `20.0` | [0.0, 1000.0] | — | `infill-linker` |
| `infill_overlap` | float | `0.45` | [0.0, 1.0] | — | `infill-linker` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `infill-linker` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `infill-linker` |
| `sparse_infill_density` | float | `20.0` | [0.0, 100.0] | — | `infill-linker` |
| `interlocking_beam` | bool | `—` | — | — | `interlocking-beams` |
| `interlocking_beam_layer_count` | int | `2` | — | — | `interlocking-beams` |
| `interlocking_beam_width` | float | `0.8` | — | — | `interlocking-beams` |
| `interlocking_boundary_avoidance` | int | `2` | — | — | `interlocking-beams` |
| `interlocking_depth` | int | `2` | — | — | `interlocking-beams` |
| `interlocking_orientation` | float | `22.5` | — | — | `interlocking-beams` |
| `line_width` | float | `—` | — | — | `interlocking-beams` |
| `nozzle_diameter` | float | `—` | — | — | `interlocking-beams` |
| `outer_wall_line_width` | float_or_percent | `0` | [0.0, 2.0] | base `nozzle_diameter` | `interlocking-beams` |
| `infill_direction` | float | `—` | [0.0, 360.0] | — | `lateral-honeycomb-infill` |
| `infill_overhang_angle` | float | `60.0` | [15.0, 75.0] | — | `lateral-honeycomb-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `lateral-honeycomb-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `lateral-honeycomb-infill` |
| `nozzle_diameter` | float | `—` | [0.1, 2.0] | — | `lateral-honeycomb-infill` |
| `sparse_infill_density` | float | `—` | [0.0, 100.0] | — | `lateral-honeycomb-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `lateral-honeycomb-infill` |
| `infill_direction` | float | `—` | [0.0, 360.0] | — | `lateral-lattice-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `lateral-lattice-infill` |
| `lateral_lattice_angle_1` | float | `-45.0` | [-75.0, 75.0] | — | `lateral-lattice-infill` |
| `lateral_lattice_angle_2` | float | `45.0` | [-75.0, 75.0] | — | `lateral-lattice-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `lateral-lattice-infill` |
| `nozzle_diameter` | float | `—` | [0.1, 2.0] | — | `lateral-lattice-infill` |
| `sparse_infill_density` | float | `—` | [0.0, 100.0] | — | `lateral-lattice-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `lateral-lattice-infill` |
| `initial_layer_print_height` | float | `0.2` | [0.01, 1.0] | — | `layer-planner-default` |
| `layer_height` | float | `0.2` | [0.01, 1.0] | — | `layer-planner-default` |
| `support_raft_layers` | int | `0` | [0.0, 100.0] | — | `layer-planner-default` |
| `bridge_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `lightning-infill` |
| `fill_multiline` | int | `1` | [1.0, 10.0] | — | `lightning-infill` |
| `infill_direction` | float | `45.0` | [0.0, 360.0] | — | `lightning-infill` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `lightning-infill` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `lightning-infill` |
| `line_width` | float | `0` | [0.0, 2.0] | — | `lightning-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `lightning-infill` |
| `prepared_plan_diagnostic` | enum | `"none"` | — (values: none|missing_piece|malformed_piece|unsupported_version|empty_plan|missing_scene) | — | `lightning-infill` |
| `sparse_infill_density` | float | `20.0` | [0.0, 100.0] | — | `lightning-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `lightning-infill` |
| `sparse_infill_speed` | float | `100.0` | >= 1.0 | — | `lightning-infill` |
| `infill_direction` | float | `—` | [0.0, 360.0] | — | `locked-zag-infill` |
| `infill_lock_depth` | float | `1.0` | [0.0, 100.0] | — | `locked-zag-infill` |
| `infill_shift_step` | float | `0.4` | [0.0, 10.0] | — | `locked-zag-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `locked-zag-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `locked-zag-infill` |
| `nozzle_diameter` | float | `—` | [0.1, 2.0] | — | `locked-zag-infill` |
| `skeleton_infill_density` | percent | `"25%"` | [0.0, 100.0] | — | `locked-zag-infill` |
| `skeleton_infill_line_width` | float_or_percent | `"100%"` | >= 0.0 | base `nozzle_diameter` | `locked-zag-infill` |
| `skin_infill_density` | percent | `"25%"` | [0.0, 100.0] | — | `locked-zag-infill` |
| `skin_infill_depth` | float | `2.0` | [0.0, 100.0] | — | `locked-zag-infill` |
| `skin_infill_line_width` | float_or_percent | `"100%"` | >= 0.0 | base `nozzle_diameter` | `locked-zag-infill` |
| `sparse_infill_density` | float | `—` | [0.0, 100.0] | — | `locked-zag-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `locked-zag-infill` |
| `symmetric_infill_y_axis` | bool | `false` | — | — | `locked-zag-infill` |
| `activate_air_filtration` | bool | `false` | — | — | `machine-gcode-emit` |
| `activate_air_filtration_during_print` | bool | `true` | — | — | `machine-gcode-emit` |
| `activate_air_filtration_on_completion` | bool | `true` | — | — | `machine-gcode-emit` |
| `activate_chamber_temp_control` | bool | `false` | — | — | `machine-gcode-emit` |
| `adaptive_bed_mesh_margin` | float | `0.0` | >= 0.0 | — | `machine-gcode-emit` |
| `auxiliary_fan` | bool | `false` | — | — | `machine-gcode-emit` |
| `bed_exclude_area` | float-list | `—` | — | — | `machine-gcode-emit` |
| `bed_mesh_max` | float-list | `[…]` | — | — | `machine-gcode-emit` |
| `bed_mesh_min` | float-list | `[…]` | — | — | `machine-gcode-emit` |
| `bed_mesh_probe_distance` | float-list | `[…]` | >= 0.0 | — | `machine-gcode-emit` |
| `bed_temperature_formula` | enum | `—` | — (values: by_first_filament|by_highest_temp) | — | `machine-gcode-emit` |
| `bed_temperature_initial_layer_single` | int | `60` | [0.0, 120.0] | — | `machine-gcode-emit` |
| `before_layer_change_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `chamber_minimal_temperature` | int | `0` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `chamber_temperature` | int | `0` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `change_extrusion_role_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `change_filament_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `complete_print_exhaust_fan_speed` | int | `80` | [0.0, 100.0] | — | `machine-gcode-emit` |
| `cool_plate_temp` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `cool_plate_temp_initial_layer` | int | `—` | [0.0, 120.0] | — | `machine-gcode-emit` |
| `cooling_tube_length` | float | `5.0` | >= 0.0 | — | `machine-gcode-emit` |
| `cooling_tube_retraction` | float | `91.5` | >= 0.0 | — | `machine-gcode-emit` |
| `curr_bed_type` | enum | `—` | — (values: Cool Plate|Engineering Plate|High Temp Plate|Textured PEI Plate|Textured Cool Plate|Supertack Plate) | — | `machine-gcode-emit` |
| `during_print_exhaust_fan_speed` | int | `60` | [0.0, 100.0] | — | `machine-gcode-emit` |
| `enable_filament_ramming` | bool | `true` | — | — | `machine-gcode-emit` |
| `enable_pressure_advance` | bool | `false` | — | — | `machine-gcode-emit` |
| `enable_prime_tower` | bool | `false` | — | — | `machine-gcode-emit` |
| `enable_tower_interface_cooldown_during_tower` | bool | `false` | — | — | `machine-gcode-emit` |
| `enable_tower_interface_features` | bool | `false` | — | — | `machine-gcode-emit` |
| `eng_plate_temp` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `eng_plate_temp_initial_layer` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `extra_loading_move` | float | `-2.0` | — | — | `machine-gcode-emit` |
| `filament_change_extrusion_role_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `filament_cooling_before_tower` | float | `10.0` | — | — | `machine-gcode-emit` |
| `filament_cooling_final_speed` | float | `3.4` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_cooling_initial_speed` | float | `2.2` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_cooling_moves` | int | `4` | [0.0, 20.0] | — | `machine-gcode-emit` |
| `filament_end_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `filament_flush_temp` | int | `0` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `filament_flush_temp_fast` | int | `0` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `filament_flush_volumetric_speed` | float | `0.0` | [0.0, 200.0] | — | `machine-gcode-emit` |
| `filament_loading_speed` | float | `28.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_loading_speed_start` | float | `3.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_max_volumetric_speed` | float | `0.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_stamping_distance` | float | `0.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_stamping_loading_speed` | float | `0.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_start_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `filament_toolchange_delay` | float | `0.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_tower_interface_print_temp` | int | `-1` | >= -1.0 | — | `machine-gcode-emit` |
| `filament_unloading_speed` | float | `90.0` | >= 0.0 | — | `machine-gcode-emit` |
| `filament_unloading_speed_start` | float | `100.0` | >= 0.0 | — | `machine-gcode-emit` |
| `gcode_flavor` | string | `—` | — | — | `machine-gcode-emit` |
| `high_current_on_filament_swap` | bool | `false` | — | — | `machine-gcode-emit` |
| `hot_plate_temp` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `hot_plate_temp_initial_layer` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `layer_change_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `line_width` | float | `—` | — | — | `machine-gcode-emit` |
| `long_retractions_when_cut` | bool | `—` | — | — | `machine-gcode-emit` |
| `machine_end_gcode` | string | `"PRINT_END"` | — | — | `machine-gcode-emit` |
| `machine_start_gcode` | string | `"M190 S[bed_temperature_initial_layer_single]\nM…"` | — | — | `machine-gcode-emit` |
| `manual_filament_change` | bool | `false` | — | — | `machine-gcode-emit` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `machine-gcode-emit` |
| `nozzle_temperature` | int | `200` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `nozzle_temperature_initial_layer` | int | `200` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `nozzle_temperature_range_high` | int | `240` | [0.0, 1500.0] | — | `machine-gcode-emit` |
| `parking_pos_retraction` | float | `92.0` | >= 0.0 | — | `machine-gcode-emit` |
| `pressure_advance` | float | `0.02` | [0.0, 2.0] | — | `machine-gcode-emit` |
| `prime_tower_width` | float | `60.0` | [1.0, 100.0] | — | `machine-gcode-emit` |
| `prime_volume_mode` | enum | `"Default"` | — (values: Default|Saving|Fast) | — | `machine-gcode-emit` |
| `printer_structure` | enum | `"undefine"` | — (values: undefine|corexy|i3|hbot|delta) | — | `machine-gcode-emit` |
| `printing_by_object_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `process_change_extrusion_role_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `retraction_distances_when_cut` | float | `—` | — | — | `machine-gcode-emit` |
| `retraction_distances_when_ec` | float | `—` | — | — | `machine-gcode-emit` |
| `single_extruder_multi_material` | bool | `true` | — | — | `machine-gcode-emit` |
| `spiral_mode` | bool | `—` | — | — | `machine-gcode-emit` |
| `start_end_points` | float-list | `—` | — | — | `machine-gcode-emit` |
| `supertack_plate_temp` | int | `—` | [0.0, 120.0] | — | `machine-gcode-emit` |
| `supertack_plate_temp_initial_layer` | int | `—` | [0.0, 120.0] | — | `machine-gcode-emit` |
| `support_air_filtration` | bool | `true` | — | — | `machine-gcode-emit` |
| `temperature_vitrification` | int | `100` | — | — | `machine-gcode-emit` |
| `textured_cool_plate_temp` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `textured_cool_plate_temp_initial_layer` | int | `—` | [0.0, 120.0] | — | `machine-gcode-emit` |
| `textured_plate_temp` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `textured_plate_temp_initial_layer` | int | `—` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `time_lapse_gcode` | string | `""` | — | — | `machine-gcode-emit` |
| `timelapse_type` | enum | `"traditional"` | — (values: traditional|smooth) | — | `machine-gcode-emit` |
| `travel_point_1_x` | float | `—` | — | — | `machine-gcode-emit` |
| `travel_point_1_y` | float | `—` | — | — | `machine-gcode-emit` |
| `travel_point_2_x` | float | `—` | — | — | `machine-gcode-emit` |
| `travel_point_2_y` | float | `—` | — | — | `machine-gcode-emit` |
| `travel_point_3_x` | float | `—` | — | — | `machine-gcode-emit` |
| `travel_point_3_y` | float | `—` | — | — | `machine-gcode-emit` |
| `travel_speed` | float | `—` | — | — | `machine-gcode-emit` |
| `wait_for_temp_on_wipe_tower` | bool | `false` | — | — | `machine-gcode-emit` |
| `wipe_tower_x` | float | `10.0` | [0.0, 300.0] | — | `machine-gcode-emit` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `monotonic-infill` |
| `detect_narrow_internal_solid_infill` | bool | `true` | — | — | `monotonic-infill` |
| `infill_direction` | float | `—` | [0.0, 360.0] | — | `monotonic-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `monotonic-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `monotonic-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `monotonic-infill` |
| `model_rotation_deg` | float | `—` | — | — | `monotonic-infill` |
| `nozzle_diameter` | float | `—` | [0.1, 2.0] | — | `monotonic-infill` |
| `seam_gap` | float_or_percent | `"10%"` | >= 0.0 | base `nozzle_diameter` | `monotonic-infill` |
| `solid_infill_direction` | float | `45.0` | [0.0, 360.0] | — | `monotonic-infill` |
| `sparse_infill_density` | float | `—` | [0.0, 100.0] | — | `monotonic-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `monotonic-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `monotonic-infill` |
| `zaa_dont_alternate_fill_direction` | bool | `—` | — | — | `monotonic-infill` |
| `zaa_enabled` | bool | `—` | — | — | `monotonic-infill` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `monotonicline-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `monotonicline-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `monotonicline-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `monotonicline-infill` |
| `model_rotation_deg` | float | `—` | — | — | `monotonicline-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `monotonicline-infill` |
| `solid_infill_direction` | float | `45.0` | [0.0, 360.0] | — | `monotonicline-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `monotonicline-infill` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `octagram-spiral-infill` |
| `bottom_surface_fill_order` | enum | `"default"` | — (values: default|outward|inward) | — | `octagram-spiral-infill` |
| `calib_flowrate_topinfill_special_order` | bool | `false` | — | — | `octagram-spiral-infill` |
| `center_of_surface_pattern` | enum | `"each_surface"` | — (values: each_surface|each_model|each_assembly) | — | `octagram-spiral-infill` |
| `initial_layer_line_width` | float_or_percent | `—` | [0.0, 2.0] | base `nozzle_diameter` | `octagram-spiral-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `octagram-spiral-infill` |
| `line_width` | float | `—` | [0.0, 2.0] | — | `octagram-spiral-infill` |
| `model_rotation_deg` | float | `—` | — | — | `octagram-spiral-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `octagram-spiral-infill` |
| `resolution` | float | `0.01` | >= 0.0 | — | `octagram-spiral-infill` |
| `solid_infill_direction` | float | `45.0` | [0.0, 360.0] | — | `octagram-spiral-infill` |
| `top_surface_fill_order` | enum | `"default"` | — (values: default|outward|inward) | — | `octagram-spiral-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `octagram-spiral-infill` |
| `bridge_speed` | float | `25.0` | — | — | `overhang-classifier-default` |
| `enable_overhang_speed` | bool | `true` | — | — | `overhang-classifier-default` |
| `inner_wall_speed` | float | `60.0` | — | — | `overhang-classifier-default` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `overhang-classifier-default` |
| `outer_wall_line_width` | float_or_percent | `0` | [0.0, 2.0] | base `nozzle_diameter` | `overhang-classifier-default` |
| `outer_wall_speed` | float | `60.0` | — | — | `overhang-classifier-default` |
| `overhang_1_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `overhang-classifier-default` |
| `overhang_2_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `overhang-classifier-default` |
| `overhang_3_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `overhang-classifier-default` |
| `overhang_4_4_speed` | float_or_percent | `0.0` | — | base `outer_wall_speed` | `overhang-classifier-default` |
| `slowdown_for_curled_perimeters` | bool | `false` | — | — | `overhang-classifier-default` |
| `thin_wall_speed` | float | `30.0` | — | — | `overhang-classifier-default` |
| `additional_cooling_fan_speed` | int | `0` | [0.0, 100.0] | — | `part-cooling` |
| `auxiliary_fan` | bool | `false` | — | — | `part-cooling` |
| `bottom_surface_speed` | float | `100.0` | >= 0.0 | — | `part-cooling` |
| `bridge_speed` | float | `25.0` | >= 0.0 | — | `part-cooling` |
| `close_fan_the_first_x_layers` | int | `1` | >= 0.0 | — | `part-cooling` |
| `dont_slow_down_outer_wall` | bool | `false` | — | — | `part-cooling` |
| `enable_overhang_bridge_fan` | bool | `true` | — | — | `part-cooling` |
| `fan_cooling_layer_time` | float | `60.0` | [0.0, 1000.0] | — | `part-cooling` |
| `fan_max_speed` | percent | `"100%"` | [0.0, 100.0] | — | `part-cooling` |
| `fan_min_speed` | percent | `"20%"` | [0.0, 100.0] | — | `part-cooling` |
| `filament_ironing_speed` | float | `0.0` | >= 0.0 | — | `part-cooling` |
| `full_fan_speed_layer` | int | `0` | [0.0, 1000.0] | — | `part-cooling` |
| `gap_infill_speed` | float | `30.0` | >= 0.0 | — | `part-cooling` |
| `initial_layer_fan_speed` | int | `-1` | [-1.0, 100.0] | — | `part-cooling` |
| `inner_wall_speed` | float | `60.0` | >= 0.0 | — | `part-cooling` |
| `internal_bridge_fan_speed` | int | `-1` | [-1.0, 100.0] | — | `part-cooling` |
| `internal_bridge_speed` | float_or_percent | `37.5` | >= 0.0 | — | `part-cooling` |
| `internal_solid_infill_speed` | float | `100.0` | >= 0.0 | — | `part-cooling` |
| `ironing_fan_speed` | int | `-1` | [-1.0, 100.0] | — | `part-cooling` |
| `ironing_speed` | float | `20.0` | >= 0.0 | — | `part-cooling` |
| `outer_wall_speed` | float | `60.0` | >= 0.0 | — | `part-cooling` |
| `overhang_fan_speed` | int | `100` | [0.0, 100.0] | — | `part-cooling` |
| `overhang_fan_threshold` | enum | `"95%"` | — (values: 0%|10%|25%|50%|75%|95%) | — | `part-cooling` |
| `part_cooling_fan_min_pwm` | int | `0` | [0.0, 100.0] | — | `part-cooling` |
| `prime_tower_speed` | float | `90.0` | >= 0.0 | — | `part-cooling` |
| `reduce_fan_stop_start_freq` | bool | `false` | — | — | `part-cooling` |
| `skirt_speed` | float | `50.0` | >= 0.0 | — | `part-cooling` |
| `slow_down_for_layer_cooling` | bool | `true` | — | — | `part-cooling` |
| `slow_down_layer_time` | float | `5.0` | [0.0, 1000.0] | — | `part-cooling` |
| `slow_down_min_speed` | float | `10.0` | >= 0.0 | — | `part-cooling` |
| `sparse_infill_speed` | float | `100.0` | >= 0.0 | — | `part-cooling` |
| `support_interface_speed` | float | `80.0` | >= 0.0 | — | `part-cooling` |
| `support_material_interface_fan_speed` | int | `-1` | [-1.0, 100.0] | — | `part-cooling` |
| `support_speed` | float | `80.0` | >= 0.0 | — | `part-cooling` |
| `thin_wall_speed` | float | `30.0` | >= 0.0 | — | `part-cooling` |
| `top_surface_speed` | float | `100.0` | >= 0.0 | — | `part-cooling` |
| `travel_speed` | float | `120.0` | >= 0.0 | — | `part-cooling` |
| `wipe_speed` | float | `96.0` | >= 0.0 | — | `part-cooling` |
| `wipe_tower_max_purge_speed` | float | `90.0` | >= 0.0 | — | `part-cooling` |
| `path_optimization_emit_layer_markers` | bool | `true` | — | — | `path-optimization-default` |
| `reduce_infill_retraction` | bool | `false` | — | — | `path-optimization-default` |
| `retract_mode` | enum | `"gcode"` | — (values: gcode|firmware) | — | `path-optimization-default` |
| `retraction_length` | float | `0.8` | — | — | `path-optimization-default` |
| `retraction_speed` | float | `30.0` | — | — | `path-optimization-default` |
| `sparse_infill_density` | float | `—` | [0.0, 100.0] | — | `path-optimization-default` |
| `z_hop` | float | `0.4` | [0.0, 5.0] | — | `path-optimization-default` |
| `fuzzy_skin` | enum | `"disabled_fuzzy"` | — (values: none|external|hole|all|allwalls|disabled_fuzzy) | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_first_layer` | bool | `false` | — | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_mode` | enum | `"displacement"` | — (values: displacement|extrusion|combined) | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_octaves` | int | `4` | [1.0, 10.0] | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_persistence` | float | `0.5` | [0.01, 1.0] | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_point_distance` | float | `0.3` | [0.01, 5.0] | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_scale` | float | `1.0` | [0.1, 500.0] | — | `perlin-fuzzy-skin` |
| `fuzzy_skin_thickness` | float | `0.2` | [0.0, 2.0] | — | `perlin-fuzzy-skin` |
| `hole_to_polyhole` | bool | `false` | — | — | `polyhole` |
| `hole_to_polyhole_max_edges` | int | `50` | — | — | `polyhole` |
| `hole_to_polyhole_threshold` | float_or_percent | `0.01` | — | — | `polyhole` |
| `hole_to_polyhole_twisted` | bool | `true` | — | — | `polyhole` |
| `nozzle_diameter` | float | `0.4` | [0.01, 2.0] | — | `polyhole` |
| `extrusion_rate_smoothing_external_perimeter_only` | bool | `false` | — | — | `pressure-equalizer` |
| `max_volumetric_extrusion_rate_slope` | float | `0.0` | >= 0.0 | — | `pressure-equalizer` |
| `max_volumetric_extrusion_rate_slope_segment_length` | float | `3.0` | [0.5, 5.0] | — | `pressure-equalizer` |
| `bed_exclude_area` | float-list | `—` | — | — | `print-validator` |
| `printable_area` | float-list | `—` | — | — | `print-validator` |
| `raft_contact_distance` | float | `0.1` | >= 0.0 | — | `raft-default` |
| `raft_expansion` | float | `1.5` | >= 0.0 | — | `raft-default` |
| `raft_first_layer_expansion` | float | `2.0` | >= 0.0 | — | `raft-default` |
| `raft_line_spacing` | float | `0.5` | >= 0.000001 | — | `raft-default` |
| `align_infill_direction_to_model` | bool | `—` | — | — | `rectilinear-infill` |
| `bridge_density` | percent | `"100%"` | [10.0, 125.0] | — | `rectilinear-infill` |
| `bridge_flow` | float | `1.0` | >= 0.0 | — | `rectilinear-infill` |
| `bridge_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `rectilinear-infill` |
| `bridge_speed` | float | `25.0` | >= 1.0 | — | `rectilinear-infill` |
| `detect_narrow_internal_solid_infill` | bool | `true` | — | — | `rectilinear-infill` |
| `dont_filter_internal_bridges` | bool | `false` | — | — | `rectilinear-infill` |
| `enable_extra_bridge_layer` | bool | `false` | — | — | `rectilinear-infill` |
| `fill_multiline` | int | `1` | [1.0, 10.0] | — | `rectilinear-infill` |
| `infill_direction` | float | `45.0` | [0.0, 360.0] | — | `rectilinear-infill` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `rectilinear-infill` |
| `internal_bridge_angle` | float | `0.0` | [0.0, 180.0] | — | `rectilinear-infill` |
| `internal_bridge_density` | percent | `"100%"` | [10.0, 125.0] | — | `rectilinear-infill` |
| `internal_bridge_flow` | float | `1.0` | >= 0.0 | — | `rectilinear-infill` |
| `internal_bridge_speed` | float_or_percent | `"150%"` | >= 1.0 | — | `rectilinear-infill` |
| `internal_solid_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `rectilinear-infill` |
| `internal_solid_infill_speed` | float | `100.0` | >= 1.0 | — | `rectilinear-infill` |
| `line_width` | float | `0` | [0.0, 2.0] | — | `rectilinear-infill` |
| `model_rotation_deg` | float | `—` | — | — | `rectilinear-infill` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `rectilinear-infill` |
| `seam_gap` | float_or_percent | `"10%"` | >= 0.0 | base `nozzle_diameter` | `rectilinear-infill` |
| `sparse_infill_density` | float | `20.0` | [0.0, 100.0] | — | `rectilinear-infill` |
| `sparse_infill_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `rectilinear-infill` |
| `sparse_infill_speed` | float | `100.0` | >= 1.0 | — | `rectilinear-infill` |
| `thick_bridges` | bool | `false` | — | — | `rectilinear-infill` |
| `thick_internal_bridges` | bool | `true` | — | — | `rectilinear-infill` |
| `top_surface_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `rectilinear-infill` |
| `top_surface_speed` | float | `60.0` | >= 1.0 | — | `rectilinear-infill` |
| `fuzzy_skin` | enum | `"disabled_fuzzy"` | — (values: none|external|hole|all|allwalls|disabled_fuzzy) | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_first_layer` | bool | `false` | — | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_mode` | enum | `"displacement"` | — (values: displacement|extrusion|combined) | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_octaves` | int | `4` | [1.0, 10.0] | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_persistence` | float | `0.5` | [0.01, 1.0] | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_point_distance` | float | `0.3` | [0.01, 5.0] | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_scale` | float | `1.0` | [0.1, 500.0] | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin_thickness` | float | `0.2` | [0.0, 2.0] | — | `ridged-multi-fuzzy-skin` |
| `fuzzy_skin` | enum | `"disabled_fuzzy"` | — (values: none|external|hole|all|allwalls|disabled_fuzzy) | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_first_layer` | bool | `false` | — | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_layers_between_ripple_offset` | int | `1` | >= 1.0 | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_mode` | enum | `"displacement"` | — (values: displacement|extrusion|combined) | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_point_distance` | float | `0.3` | [0.01, 5.0] | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_ripple_offset` | percent | `"50%"` | [0.0, 100.0] | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_ripples_per_layer` | int | `15` | >= 1.0 | — | `ripple-fuzzy-skin` |
| `fuzzy_skin_thickness` | float | `0.2` | [0.0, 2.0] | — | `ripple-fuzzy-skin` |
| `seam_position` | enum | `"aligned"` | — (values: nearest|rear|random|aligned|aligned_back) | — | `seam-placer` |
| `staggered_inner_seams` | bool | `false` | — | — | `seam-placer` |
| `seam_position` | enum | `"aligned"` | — (values: nearest|rear|random|aligned|aligned_back) | — | `seam-planner-default` |
| `belt_printer` | bool | `—` | — | — | `skirt-brim` |
| `belt_slice_rotation` | string | `—` | — (values: none|x|y|z) | — | `skirt-brim` |
| `belt_slice_rotation_angle` | float | `—` | — | — | `skirt-brim` |
| `belt_support_floor_offset` | float | `—` | — | — | `skirt-brim` |
| `belt_z_shift` | float | `—` | — | — | `skirt-brim` |
| `brim_ears_detection_length` | float | `1.0` | >= 0.0 | — | `skirt-brim` |
| `brim_ears_max_angle` | float | `125.0` | [0.0, 180.0] | — | `skirt-brim` |
| `brim_object_gap` | float | `0.0` | [0.0, 2.0] | — | `skirt-brim` |
| `brim_type` | enum | `"auto_brim"` | — (values: auto_brim|brim_ears|painted|outer_only|inner_only|outer_and_inner|no_brim) | — | `skirt-brim` |
| `brim_width` | float | `8.0` | [0.0, 30.0] | — | `skirt-brim` |
| `draft_shield` | enum | `"disabled"` | — (values: disabled|enabled) | — | `skirt-brim` |
| `filament_diameter` | float | `1.75` | >= 0.1 | — | `skirt-brim` |
| `initial_layer_print_height` | float | `0.2` | [0.01, 1.0] | — | `skirt-brim` |
| `layer_height` | float | `0.2` | >= 0.01 | — | `skirt-brim` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `skirt-brim` |
| `min_skirt_length` | float | `0.0` | >= 0.0 | — | `skirt-brim` |
| `single_loop_draft_shield` | bool | `false` | — | — | `skirt-brim` |
| `skirt_brim_enabled` | bool | `true` | — | — | `skirt-brim` |
| `skirt_distance` | float | `3.0` | [0.0, 20.0] | — | `skirt-brim` |
| `skirt_height` | int | `1` | [1.0, 10.0] | — | `skirt-brim` |
| `skirt_loops` | int | `6` | [0.0, 20.0] | — | `skirt-brim` |
| `skirt_start_angle` | float | `-135.0` | [-180.0, 180.0] | — | `skirt-brim` |
| `skirt_type` | enum | `"combined"` | — (values: combined|perobject) | — | `skirt-brim` |
| `elefant_foot_compensation` | float | `0.0` | >= 0.0 | — | `slice-compensation` |
| `elefant_foot_compensation_layers` | int | `1` | >= 1.0 | — | `slice-compensation` |
| `initial_layer_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `slice-compensation` |
| `layer_height` | float | `—` | >= 0.0 | — | `slice-compensation` |
| `line_width` | float | `—` | >= 0.0 | — | `slice-compensation` |
| `nozzle_diameter` | float | `—` | — | — | `slice-compensation` |
| `outer_wall_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `slice-compensation` |
| `slice_closing_radius` | float | `—` | >= 0.0 | — | `slice-compensation` |
| `support_raft_layers` | int | `0` | [0.0, 20.0] | — | `slice-compensation` |
| `xy_contour_compensation` | float | `0.0` | — | — | `slice-compensation` |
| `xy_hole_compensation` | float | `0.0` | — | — | `slice-compensation` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `support-linker` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `support-linker` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `support-linker` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `support-linker` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `support-surface-ironing` |
| `support_ironing` | bool | `false` | — | — | `support-surface-ironing` |
| `support_ironing_flow` | percent | `"10%"` | [0.0, 100.0] | — | `support-surface-ironing` |
| `support_ironing_spacing` | float | `0.1` | [0.01, 1.0] | — | `support-surface-ironing` |
| `support_ironing_speed` | float | `30.0` | >= 1.0 | — | `support-surface-ironing` |
| `infill_direction` | float | `45.0` | [0.0, 360.0] | — | `top-surface-ironing` |
| `ironing_angle` | float | `0.0` | [0.0, 359.0] | — | `top-surface-ironing` |
| `ironing_angle_fixed` | bool | `false` | — | — | `top-surface-ironing` |
| `ironing_flow` | float | `10.0` | [0.0, 100.0] | — | `top-surface-ironing` |
| `ironing_inset` | float | `0.0` | [0.0, 100.0] | — | `top-surface-ironing` |
| `ironing_pattern` | enum | `"rectilinear"` | — (values: rectilinear) | — | `top-surface-ironing` |
| `ironing_spacing` | float | `0.1` | [0.01, 1.0] | — | `top-surface-ironing` |
| `ironing_speed` | float | `20.0` | >= 1.0 | — | `top-surface-ironing` |
| `ironing_type` | enum | `"no ironing"` | — (values: no ironing|top|topmost|solid) | — | `top-surface-ironing` |
| `enable_support` | bool | `false` | — | — | `traditional-support` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `traditional-support` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `traditional-support` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `traditional-support` |
| `support_angle` | float | `60.0` | [0.0, 90.0] | — | `traditional-support` |
| `support_base_pattern_spacing` | float | `2.5` | [0.0, 100.0] | — | `traditional-support` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `traditional-support` |
| `support_interface_flow` | percent | `"100%"` | >= 0.0 | — | `traditional-support` |
| `support_interface_loop_pattern` | bool | `false` | — | — | `traditional-support` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `traditional-support` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `traditional-support` |
| `support_speed` | float | `50.0` | >= 1.0 | — | `traditional-support` |
| `support_style` | enum | `"default"` | — (values: default|grid|snug|organic|tree_slim|tree_strong|tree_hybrid) | — | `traditional-support` |
| `enable_support` | bool | `false` | — | — | `traditional-support-body` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `traditional-support-body` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-body` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `traditional-support-body` |
| `support_angle` | float | `60.0` | [0.0, 90.0] | — | `traditional-support-body` |
| `support_base_pattern_spacing` | float | `2.5` | [0.0, 100.0] | — | `traditional-support-body` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `traditional-support-body` |
| `support_interface_flow` | percent | `"100%"` | >= 0.0 | — | `traditional-support-body` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-body` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `traditional-support-body` |
| `support_style` | enum | `"default"` | — (values: default|grid|snug|organic|tree_slim|tree_strong|tree_hybrid) | — | `traditional-support-body` |
| `enable_support` | bool | `false` | — | — | `traditional-support-body-grid` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `traditional-support-body-grid` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-body-grid` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `traditional-support-body-grid` |
| `support_angle` | float | `60.0` | [0.0, 90.0] | — | `traditional-support-body-grid` |
| `support_base_pattern_spacing` | float | `2.5` | [0.0, 100.0] | — | `traditional-support-body-grid` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `traditional-support-body-grid` |
| `support_interface_flow` | percent | `"100%"` | >= 0.0 | — | `traditional-support-body-grid` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-body-grid` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `traditional-support-body-grid` |
| `support_style` | enum | `"default"` | — (values: default|grid|snug|organic|tree_slim|tree_strong|tree_hybrid) | — | `traditional-support-body-grid` |
| `enable_support` | bool | `false` | — | — | `traditional-support-body-honeycomb` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `traditional-support-body-honeycomb` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-body-honeycomb` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `traditional-support-body-honeycomb` |
| `support_angle` | float | `60.0` | [0.0, 90.0] | — | `traditional-support-body-honeycomb` |
| `support_base_pattern_spacing` | float | `2.5` | [0.0, 100.0] | — | `traditional-support-body-honeycomb` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `traditional-support-body-honeycomb` |
| `support_interface_flow` | percent | `"100%"` | >= 0.0 | — | `traditional-support-body-honeycomb` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-body-honeycomb` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `traditional-support-body-honeycomb` |
| `support_style` | enum | `"default"` | — (values: default|grid|snug|organic|tree_slim|tree_strong|tree_hybrid) | — | `traditional-support-body-honeycomb` |
| `enable_support` | bool | `false` | — | — | `traditional-support-interface-grid` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `traditional-support-interface-grid` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-interface-grid` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `traditional-support-interface-grid` |
| `support_angle` | float | `60.0` | [0.0, 90.0] | — | `traditional-support-interface-grid` |
| `support_base_pattern_spacing` | float | `2.5` | [0.0, 100.0] | — | `traditional-support-interface-grid` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `traditional-support-interface-grid` |
| `support_interface_flow` | percent | `"100%"` | >= 0.0 | — | `traditional-support-interface-grid` |
| `support_interface_loop_pattern` | bool | `false` | — | — | `traditional-support-interface-grid` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-interface-grid` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `traditional-support-interface-grid` |
| `support_style` | enum | `"default"` | — (values: default|grid|snug|organic|tree_slim|tree_strong|tree_hybrid) | — | `traditional-support-interface-grid` |
| `belt_printer` | bool | `—` | — | — | `traditional-support-planner` |
| `belt_slice_rotation` | string | `—` | — (values: none|x|y|z) | — | `traditional-support-planner` |
| `belt_slice_rotation_angle` | float | `—` | — | — | `traditional-support-planner` |
| `belt_support_floor_offset` | float | `—` | — | — | `traditional-support-planner` |
| `belt_z_shift` | float | `—` | — | — | `traditional-support-planner` |
| `enable_support` | bool | `false` | — | — | `traditional-support-planner` |
| `independent_support_layer_height` | bool | `true` | — | — | `traditional-support-planner` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `traditional-support-planner` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `traditional-support-planner` |
| `nozzle_diameter` | float | `0.4` | >= 0.0 | — | `traditional-support-planner` |
| `support_area_rasterizer` | enum | `"legacy_semantic"` | — (values: agg|legacy_semantic) | — | `traditional-support-planner` |
| `support_base_pattern_spacing` | float | `2.5` | [0.1, 10.0] | — | `traditional-support-planner` |
| `support_bottom_z_distance` | float | `—` | >= 0.0 | — | `traditional-support-planner` |
| `support_interface_bottom_layers` | int | `-1` | [-1.0, 10.0] | — | `traditional-support-planner` |
| `support_interface_top_layers` | int | `2` | [0.0, 10.0] | — | `traditional-support-planner` |
| `support_layer_height_mm` | float | `0.0` | [0.0, 1.0] | — | `traditional-support-planner` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `traditional-support-planner` |
| `support_object_first_layer_gap` | float | `—` | >= 0.0 | — | `traditional-support-planner` |
| `support_object_xy_distance` | float | `0.35` | [0.0, 10.0] | — | `traditional-support-planner` |
| `support_overhang_angle` | float | `30.0` | [0.0, 90.0] | — | `traditional-support-planner` |
| `support_threshold_angle` | float | `30.0` | [0.0, 90.0] | — | `traditional-support-planner` |
| `support_top_z_distance` | float | `0.2` | [0.0, 5.0] | — | `traditional-support-planner` |
| `enable_support` | bool | `false` | — | — | `tree-support` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `tree-support` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `tree-support` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `tree-support` |
| `support_base_pattern_spacing` | float | `2.5` | [0.0, 100.0] | — | `tree-support` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `tree-support` |
| `support_interface_flow` | percent | `"100%"` | >= 0.0 | — | `tree-support` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `tree-support` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `tree-support` |
| `support_speed` | float | `50.0` | >= 1.0 | — | `tree-support` |
| `tree_support_wall_count` | int | `1` | [0.0, 10.0] | — | `tree-support` |
| `base_raft_layers` | int | `1` | [0.0, 20.0] | — | `tree-support-planner` |
| `belt_printer` | bool | `—` | — | — | `tree-support-planner` |
| `belt_slice_rotation` | string | `—` | — (values: none|x|y|z) | — | `tree-support-planner` |
| `belt_slice_rotation_angle` | float | `—` | — | — | `tree-support-planner` |
| `belt_support_floor_offset` | float | `—` | — | — | `tree-support-planner` |
| `belt_z_shift` | float | `—` | — | — | `tree-support-planner` |
| `enable_support` | bool | `false` | — | — | `tree-support-planner` |
| `independent_support_layer_height` | bool | `true` | — | — | `tree-support-planner` |
| `interface_raft_layers` | int | `0` | [0.0, 20.0] | — | `tree-support-planner` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `tree-support-planner` |
| `max_bridge_length` | float | `10.0` | >= 0.0 | — | `tree-support-planner` |
| `nozzle_diameter` | float | `0.4` | >= 0.0 | — | `tree-support-planner` |
| `num_top_base_interface_layers` | int | `0` | [0.0, 10.0] | — | `tree-support-planner` |
| `raft_first_layer_density` | float | `90.0` | [10.0, 100.0] | — | `tree-support-planner` |
| `support_bottom_interface_spacing` | float | `0.5` | >= -1.0 | — | `tree-support-planner` |
| `support_bottom_z_distance` | float | `—` | >= 0.0 | — | `tree-support-planner` |
| `support_branch_merge_distance_mm` | float | `0.8` | >= 0.0 | — | `tree-support-planner` |
| `support_interface_bottom_layers` | int | `-1` | [-1.0, 10.0] | — | `tree-support-planner` |
| `support_interface_spacing` | float | `0.4` | [0.0, 2.0] | — | `tree-support-planner` |
| `support_interface_top_layers` | int | `2` | [0.0, 10.0] | — | `tree-support-planner` |
| `support_layer_height_mm` | float | `0.0` | [0.0, 1.0] | — | `tree-support-planner` |
| `support_line_width` | float_or_percent | `0.0` | [0.0, 1000.0] | base `nozzle_diameter` | `tree-support-planner` |
| `support_max_branches_per_layer` | int | `1024` | [1.0, 10000.0] | — | `tree-support-planner` |
| `support_object_first_layer_gap` | float | `—` | >= 0.0 | — | `tree-support-planner` |
| `support_object_xy_distance` | float | `0.35` | [0.0, 10.0] | — | `tree-support-planner` |
| `support_on_build_plate_only` | bool | `false` | — | — | `tree-support-planner` |
| `support_raft_layers` | int | `0` | [0.0, 20.0] | — | `tree-support-planner` |
| `support_style` | enum | `"default"` | — (values: default|grid|snug|organic|tree_slim|tree_strong|tree_hybrid) | — | `tree-support-planner` |
| `support_top_z_distance` | float | `0.2` | [0.0, 5.0] | — | `tree-support-planner` |
| `tree_support_angle_slow` | float | `25.0` | [10.0, 85.0] | — | `tree-support-planner` |
| `tree_support_auto_brim` | bool | `true` | — | — | `tree-support-planner` |
| `tree_support_branch_angle` | float | `45.0` | [0.0, 75.0] | — | `tree-support-planner` |
| `tree_support_branch_angle_organic` | float | `40.0` | [0.0, 60.0] | — | `tree-support-planner` |
| `tree_support_branch_diameter` | float | `5.0` | [0.5, 20.0] | — | `tree-support-planner` |
| `tree_support_branch_diameter_angle` | float | `5.0` | [0.0, 90.0] | — | `tree-support-planner` |
| `tree_support_branch_diameter_organic` | float | `2.0` | [1.0, 10.0] | — | `tree-support-planner` |
| `tree_support_branch_distance` | float | `1.0` | [0.1, 10.0] | — | `tree-support-planner` |
| `tree_support_branch_distance_organic` | float | `1.0` | [1.0, 10.0] | — | `tree-support-planner` |
| `tree_support_brim_width` | float | `3.0` | >= 0.0 | — | `tree-support-planner` |
| `tree_support_tip_diameter` | float | `0.8` | [0.1, 100.0] | — | `tree-support-planner` |
| `tree_support_top_rate` | percent | `"30%"` | [5.0, 100.0] | — | `tree-support-planner` |
| `tree_support_wall_count` | int | `1` | [0.0, 10.0] | — | `tree-support-planner` |
| `fuzzy_skin` | enum | `"disabled_fuzzy"` | — (values: none|external|hole|all|allwalls|disabled_fuzzy) | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_first_layer` | bool | `false` | — | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_mode` | enum | `"displacement"` | — (values: displacement|extrusion|combined) | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_octaves` | int | `4` | [1.0, 10.0] | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_persistence` | float | `0.5` | [0.01, 1.0] | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_point_distance` | float | `0.3` | [0.01, 5.0] | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_scale` | float | `1.0` | [0.1, 500.0] | — | `voronoi-fuzzy-skin` |
| `fuzzy_skin_thickness` | float | `0.2` | [0.0, 2.0] | — | `voronoi-fuzzy-skin` |
| `bridge_density` | percent | `"100%"` | [10.0, 125.0] | — | `wave-overhangs` |
| `bridge_flow` | float | `1.0` | >= 0.0 | — | `wave-overhangs` |
| `bridge_line_width` | float_or_percent | `0.0` | [0.0, 2.0] | base `nozzle_diameter` | `wave-overhangs` |
| `bridge_speed` | float | `25.0` | >= 1.0 | — | `wave-overhangs` |
| `internal_bridge_density` | percent | `"100%"` | [10.0, 125.0] | — | `wave-overhangs` |
| `internal_bridge_flow` | float | `1.0` | [0.0, 2.0] | — | `wave-overhangs` |
| `layer_height` | float | `0.2` | [0.01, 2.0] | — | `wave-overhangs` |
| `nozzle_diameter` | float | `0.4` | [0.1, 2.0] | — | `wave-overhangs` |
| `thick_bridges` | bool | `false` | — | — | `wave-overhangs` |
| `thick_internal_bridges` | bool | `true` | — | — | `wave-overhangs` |
| `wall_loops` | int | `2` | [1.0, 10.0] | — | `wave-overhangs` |
| `wave_overhang_anchor_depth_mm` | float | `0.0` | [0.0, 20.0] | — | `wave-overhangs` |
| `wave_overhang_flow_mm3_per_mm` | float | `0.15` | [0.02, 1.5] | — | `wave-overhangs` |
| `wave_overhang_line_spacing` | float | `0.35` | [0.01, 5.0] | — | `wave-overhangs` |
| `wave_overhang_max_iterations` | int | `0` | [0.0, 500.0] | — | `wave-overhangs` |
| `wave_overhang_min_length` | float | `0.0` | [0.0, 100.0] | — | `wave-overhangs` |
| `wave_overhang_min_new_area` | float | `0.01` | [0.0, 10.0] | — | `wave-overhangs` |
| `wave_overhang_minimum_width` | float | `0.7` | [0.0, 10.0] | — | `wave-overhangs` |
| `wave_overhang_pattern` | string | `"smart"` | — | — | `wave-overhangs` |
| `wave_overhang_perimeter_overlap` | float | `0.1` | [0.0, 5.0] | — | `wave-overhangs` |
| `wave_overhang_print_speed` | float | `2.0` | >= 0.1 | — | `wave-overhangs` |
| `bed_exclude_area` | float-list | `—` | — | — | `wipe-tower` |
| `belt_printer` | bool | `—` | — | — | `wipe-tower` |
| `belt_purge_tower_enabled` | bool | `—` | — | — | `wipe-tower` |
| `belt_slice_rotation` | string | `—` | — (values: none|x|y|z) | — | `wipe-tower` |
| `belt_slice_rotation_angle` | float | `—` | — | — | `wipe-tower` |
| `belt_support_floor_offset` | float | `—` | — | — | `wipe-tower` |
| `belt_z_shift` | float | `—` | — | — | `wipe-tower` |
| `enable_filament_ramming` | bool | `true` | — | — | `wipe-tower` |
| `enable_prime_tower` | bool | `false` | — | — | `wipe-tower` |
| `enable_tower_interface_features` | bool | `false` | — | — | `wipe-tower` |
| `extruder_printable_area` | string | `—` | — | — | `wipe-tower` |
| `extruder_printable_height` | float | `0.0` | [0.0, 1000.0] | — | `wipe-tower` |
| `filament_minimal_purge_on_wipe_tower` | float | `15.0` | >= 0.0 | — | `wipe-tower` |
| `filament_multitool_ramming` | bool | `false` | — | — | `wipe-tower` |
| `filament_multitool_ramming_flow` | float | `10.0` | >= 0.0 | — | `wipe-tower` |
| `filament_multitool_ramming_volume` | float | `10.0` | >= 0.0 | — | `wipe-tower` |
| `filament_prime_volume` | float | `—` | >= 1.0 | — | `wipe-tower` |
| `filament_ramming_parameters` | string | `"120 100 6.6 6.8 7.2 7.6 7.9 8.2 8.7 9.4 9.9 10.…"` | — | — | `wipe-tower` |
| `filament_tower_interface_pre_extrusion_dist` | float | `10.0` | >= 0.0 | — | `wipe-tower` |
| `filament_tower_interface_pre_extrusion_length` | float | `0.0` | >= 0.0 | — | `wipe-tower` |
| `filament_tower_interface_purge_volume` | float | `20.0` | >= 0.0 | — | `wipe-tower` |
| `filament_tower_ironing_area` | float | `4.0` | >= 0.0 | — | `wipe-tower` |
| `flush_into_infill` | bool | `false` | — | — | `wipe-tower` |
| `flush_into_objects` | bool | `false` | — | — | `wipe-tower` |
| `flush_into_support` | bool | `true` | — | — | `wipe-tower` |
| `flush_multiplier` | float | `0.3` | >= 0.0 | — | `wipe-tower` |
| `flush_multiplier_fast` | float | `1.2` | >= 0.0 | — | `wipe-tower` |
| `flush_volumes_matrix` | float-list | `—` | — | — | `wipe-tower` |
| `grab_length` | float | `0.0` | >= 0.0 | — | `wipe-tower` |
| `layer_height` | float | `—` | >= 0.01 | — | `wipe-tower` |
| `line_width` | float | `0.4` | [0.0, 2.0] | — | `wipe-tower` |
| `prime_tower_brim_width` | float | `3.0` | >= -1.0 | — | `wipe-tower` |
| `prime_tower_enable_framework` | bool | `false` | — | — | `wipe-tower` |
| `prime_tower_flat_ironing` | bool | `false` | — | — | `wipe-tower` |
| `prime_tower_infill_gap` | percent | `"150%"` | >= 100.0 | — | `wipe-tower` |
| `prime_tower_skip_points` | bool | `true` | — | — | `wipe-tower` |
| `prime_tower_width` | float | `60.0` | [1.0, 100.0] | — | `wipe-tower` |
| `prime_volume` | float | `45.0` | >= 1.0 | — | `wipe-tower` |
| `prime_volume_mode` | enum | `"Default"` | — (values: Default|Saving|Fast) | — | `wipe-tower` |
| `printable_area` | float-list | `—` | — | — | `wipe-tower` |
| `retract_length` | float | `2.0` | [0.0, 20.0] | — | `wipe-tower` |
| `single_extruder_multi_material` | bool | `true` | — | — | `wipe-tower` |
| `timelapse_type` | enum | `"traditional"` | — (values: traditional|smooth) | — | `wipe-tower` |
| `tool_change_on_wipe_tower` | bool | `false` | — | — | `wipe-tower` |
| `wipe_tower_bridging` | float | `10.0` | — | — | `wipe-tower` |
| `wipe_tower_cone_angle` | float | `30.0` | [0.0, 90.0] | — | `wipe-tower` |
| `wipe_tower_extra_flow` | percent | `"100%"` | [100.0, 300.0] | — | `wipe-tower` |
| `wipe_tower_extra_rib_length` | float | `0.0` | <= 300.0 | — | `wipe-tower` |
| `wipe_tower_filament` | int | `0` | >= 0.0 | — | `wipe-tower` |
| `wipe_tower_fillet_wall` | bool | `true` | — | — | `wipe-tower` |
| `wipe_tower_no_sparse_layers` | bool | `false` | — | — | `wipe-tower` |
| `wipe_tower_rib_width` | float | `8.0` | [0.0, 300.0] | — | `wipe-tower` |
| `wipe_tower_rotation_angle` | float | `0.0` | — | — | `wipe-tower` |
| `wipe_tower_wall_type` | enum | `"rib"` | — (values: rectangle|cone|rib) | — | `wipe-tower` |
| `wipe_tower_x` | float | `10.0` | [0.0, 300.0] | — | `wipe-tower` |
| `wipe_tower_y` | float | `10.0` | [0.0, 300.0] | — | `wipe-tower` |
| `zaa_dont_alternate_fill_direction` | bool | `—` | — | — | `z-anti-aliasing` |
| `zaa_enabled` | bool | `—` | — | — | `z-anti-aliasing` |
| `zaa_min_z` | float | `—` | [0.0, 100.0] | — | `z-anti-aliasing` |
| `zaa_minimize_perimeter_height` | float | `—` | [0.0, 90.0] | — | `z-anti-aliasing` |
<!-- END GENERATED: module-config-keys -->

**Note — `dont_filter_internal_bridges`:** since packet 234a the value selects
between canonical lower-layer support filtering semantics, not merely a sliver
guard: `false` maps to canonical `ibfDisabled` (full filtering — internal-bridge
sites are qualified against the committed layer below via
`unsupported_span_areas`/`qualify_internal_bridge_surface`, with the partial-area
`9*spacing^2` gate applied; expansion multiplier 3), and `true` maps to canonical
`ibfNofilter` (bypass of the area/partial gate; expansion multiplier 1). The
qualification runs in the ShellClassification prepass
(`crates/slicer-runtime/src/slice_postprocess_prepass.rs`), which also reads
`internal_bridge_angle`, `bridge_line_width`, `internal_bridge_flow`, and
`enable_extra_bridge_layer` to author one bridge angle per qualified polygon;
the `claim:bridge-fill` module emits those polygons at those angles.

**Note — `support_interface_bottom_layers`:** the key remains user-visible with
default `-1`. Negative values mirror the configured top-interface count; positive
values request bottom-interface geometry emitted as structural
`SupportPlanIR` interface regions. Code `1003` is retired.

**Note — `dont_filter_internal_bridges`:** the manifest remains a boolean
compatibility surface: `false` maps to canonical `ibfDisabled` (full filtering,
expansion multiplier 3), while `true` maps to `ibfNofilter` (bypass of the
area/partial gate, expansion multiplier 1).

**Note — `bridge_line_width` and spacing:** for rectilinear infill, a zero
`bridge_line_width` falls back to `nozzle_diameter`; bridge extrusion spacing is
that diameter plus `0.05 mm`, distinct from `resolve_role_width`.

**Note — `wave-overhangs` factors:** `speed_factor` is
`wave_overhang_print_speed / bridge_speed`; `flow_factor` is
`wave_overhang_flow_mm3_per_mm / (nozzle_diameter × effective_layer_height)`.
Ratios outside the emitter's representable range are rejected rather than
silently clamped.

### `seam_position` values

Accepted on both `seam-placer` and `seam-planner-default` (default `"aligned"` —
packet 180 changed the default from `"nearest"` in both manifests together, matching
OrcaSlicer's canonical `spAligned` default):

- `nearest` — per-layer nearest-candidate seam placement.
- `rear` — select the candidate with the highest Y coordinate (rear of the print bed).
- `random` — pseudo-random candidate selection based on layer index.
- `aligned` — cross-layer chained + spline-smoothed seam computed in the SeamPlanning prepass (`seam-planner-default`) and snapped to real wall candidates by `seam-placer` (see ADR-0046). Default mode since packet 180.
- `aligned_back` — same as `aligned` with a rear (max-Y) bias in candidate scoring.

## Host-registered config keys (generated)

Keys consumed by host built-ins, mirrored from their code source of truth
(`feedrate.rs::FeedrateConfig` for per-role speeds in mm/s;
`resolved_config.rs::ResolvedConfig` for shell-window / slicing-precision /
fill-role keys; named `DEFAULT_*` constants in `run.rs` / `pipeline.rs` for keys
read directly from the config source) via `docs/config/host-keys.toml`, which the
`host_keys_doc_lock_tdd` slicer-runtime test (`crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`) holds equal to those defaults
(the speed check is exhaustive — adding a `FeedrateConfig` field fails the build
until it is documented). In CI this staleness check runs through the
`check-deviations --check` step (`.github/workflows/ci.yml`), which invokes the
same `gen-config-docs --check` code path. Per-role speeds feed
`DefaultGCodeEmitter::resolve_feedrate(role, paint_layer, …)`, which emits F-tokens
in mm/min (see `docs/08_coordinate_system.md` "F-Token Formatting Convention").

<!-- BEGIN GENERATED: host-speeds (cargo xtask gen-config-docs) -->
| Key | Type | Default | Range | Base key | Source |
|---|---|---|---|---|---|
| `bottom_surface_speed` | float | `100.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `bridge_speed` | float | `25.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `filament_ironing_speed` | float | `0.0` | >= 0 (0 = use ironing_speed) | — | `feedrate.rs::FeedrateConfig` |
| `gap_infill_speed` | float | `30.0` | >= 0 (0 selects emitter-owned volumetric AUTO (ADR-0072)) | — | `feedrate.rs::FeedrateConfig` |
| `initial_layer_infill_speed` | float | `60.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `initial_layer_speed` | float | `30.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `initial_layer_travel_speed` | float_or_percent | `120.0` | > 0 (canonical coFloatsOrPercents over travel_speed; percent resolves in FeedrateConfig::from_raw_config) | — | `feedrate.rs::FeedrateConfig` |
| `inner_wall_speed` | float | `60.0` | >= 0 (0 selects emitter-owned volumetric AUTO (ADR-0072)) | — | `feedrate.rs::FeedrateConfig` |
| `internal_bridge_speed` | float_or_percent | `37.5` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `internal_solid_infill_speed` | float | `100.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `ironing_speed` | float | `20.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `outer_wall_speed` | float | `60.0` | >= 0 (0 selects emitter-owned volumetric AUTO (ADR-0072)) | — | `feedrate.rs::FeedrateConfig` |
| `overhang_1_4_speed` | float | `0.0` | >= 0 (0 = no override (packet 57)) | — | `feedrate.rs::FeedrateConfig` |
| `overhang_2_4_speed` | float | `0.0` | >= 0 (0 = no override (packet 57)) | — | `feedrate.rs::FeedrateConfig` |
| `overhang_3_4_speed` | float | `0.0` | >= 0 (0 = no override (packet 57)) | — | `feedrate.rs::FeedrateConfig` |
| `overhang_4_4_speed` | float | `0.0` | >= 0 (0 = no override (packet 57)) | — | `feedrate.rs::FeedrateConfig` |
| `prime_tower_speed` | float | `90.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `skirt_speed` | float | `50.0` | >= 0 (0 = use the default layer extrusion speed; canonical min 0) | — | `feedrate.rs::FeedrateConfig` |
| `sparse_infill_speed` | float | `100.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `support_interface_speed` | float | `80.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `support_speed` | float | `80.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `thin_wall_speed` | float | `30.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `top_surface_speed` | float | `100.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `travel_speed` | float | `120.0` | > 0 | — | `feedrate.rs::FeedrateConfig` |
| `travel_speed_z` | float | `0.0` | >= 0 (0 = use travel_speed for Z) | — | `feedrate.rs::FeedrateConfig` |
| `wipe_speed` | float | `96.0` | >= 0 (canonical min 0; canonical coFloatOrPercent over travel_speed) | — | `feedrate.rs::FeedrateConfig` |
| `wipe_tower_max_purge_speed` | float | `90.0` | >= 10.0 (canonical min 10) | — | `feedrate.rs::FeedrateConfig` |
| `bottom_fill_holder` | string | `"rectilinear-infill"` | — (holder of claim:bottom-fill (packet 37)) | — | `resolved_config.rs::ResolvedConfig` |
| `bottom_shell_layers` | int | `3` | [1, 10] | — | `resolved_config.rs::ResolvedConfig` |
| `bridge_fill_holder` | string | `"rectilinear-infill"` | — (holder of claim:bridge-fill (packet 37)) | — | `resolved_config.rs::ResolvedConfig` |
| `bridge_no_support` | bool | `false` | — | — | `resolved_config.rs::ResolvedConfig` |
| `enforce_support_layers` | int | `0` | [0, 5000] | — | `resolved_config.rs::ResolvedConfig` |
| `filament_max_volumetric_speed` | float | `0.0` | >= 0 (filament-scoped declared extension; 0 = unavailable when role speed requests volumetric auto; automatic role speed resolves per move in DefaultGCodeEmitter::emit_gcode) | — | `resolved_config.rs::ResolvedConfig` |
| `gcode_resolution` | float | `0.0125` | >= 0 (D-P tolerance for walls / brim) | — | `resolved_config.rs::ResolvedConfig` |
| `gcode_xy_decimals` | int | `3` | [1, 6] (X / Y / Z token formatting) | — | `resolved_config.rs::ResolvedConfig` |
| `infill_resolution` | float | `0.04` | >= 0 (D-P tolerance for infill / bridge / top / bottom) | — | `resolved_config.rs::ResolvedConfig` |
| `internal_solid_fill_holder` | string | `"rectilinear-infill"` | — (holder of claim:internal-solid-fill (ADR-0076); canonical group_fills selects stInternalSolid from internal_solid_infill_pattern) | — | `resolved_config.rs::ResolvedConfig` |
| `machine_load_filament_time` | float | `0.0` | >= 0 (canonical coFloat, default 0.0 seconds (PrintConfig.cpp init_fff_params); charged on every ToolChange as part of the plain-sum load+unload+tool_change estimate addition (DEV-260(a))) | — | `resolved_config.rs::ResolvedConfig` |
| `machine_tool_change_time` | float | `0.0` | >= 0 (canonical coFloat, default 0.0 seconds (PrintConfig.cpp init_fff_params); charged on every ToolChange as part of the plain-sum load+unload+tool_change estimate addition (DEV-260(a))) | — | `resolved_config.rs::ResolvedConfig` |
| `machine_unload_filament_time` | float | `0.0` | >= 0 (canonical coFloat, default 0.0 seconds (PrintConfig.cpp init_fff_params); charged on every ToolChange as part of the plain-sum load+unload+tool_change estimate addition (DEV-260(a))) | — | `resolved_config.rs::ResolvedConfig` |
| `min_segment_length` | float | `0.05` | >= 0 (short-segment dropper) | — | `resolved_config.rs::ResolvedConfig` |
| `mmu_segmented_region_interlocking_depth` | float | `0.0` | >= 0 (mm; on EVEN layer indices this depth replaces (never adds to) `mmu_segmented_region_max_width`, giving the interlocking alternation. 0 disables. Canonical default 0. Canonical's tooltip claims the key is ignored when max_width is 0 or when depth > max_width; `cut_segmented_layers` implements neither clause and this port matches the code, not the tooltip.) | — | `resolved_config.rs::ResolvedConfig` |
| `mmu_segmented_region_max_width` | float | `0.0` | >= 0 (mm; clips every painted MMU region to a band this wide measured in from the layer outline. 0 disables. Consumed by the host paint-segmentation prepass (`run_phase5_width_limit` -> `cut_segmented_layers`). Canonical default 0.) | — | `resolved_config.rs::ResolvedConfig` |
| `printable_height` | float | `250.0` | >= 0 (build-volume height; objects taller are rejected before slicing. Intended deviation from canonical's 100.0 — matches this tree's 250 × 250 mm printable_area default and the value the emitter has always advertised.) | — | `resolved_config.rs::ResolvedConfig` |
| `resolution` | float | `0.01` | >= 0 (clamped up to 0.001 by the resolver, canonical `normalize_fdm`) (slicing-time contour simplification before walls / infill (OrcaSlicer `resolution`)) | — | `resolved_config.rs::ResolvedConfig` |
| `silent_mode` | bool | `false` | — (select the stealth variant of every configured machine_max_* pair for the time estimator (canonical GCodeProcessor stealth estimator); false = byte-identical output (wayfinder ticket 117)) | — | `resolved_config.rs::ResolvedConfig` |
| `slice_closing_radius` | float | `0.049` | >= 0 (per-layer Clipper2 close) | — | `resolved_config.rs::ResolvedConfig` |
| `sparse_fill_holder` | string | `"rectilinear-infill"` | — (holder of claim:sparse-fill (packet 37)) | — | `resolved_config.rs::ResolvedConfig` |
| `support_bottom_z_distance` | float | `0.2` | >= 0 | — | `resolved_config.rs::ResolvedConfig` |
| `support_critical_regions_only` | bool | `false` | — | — | `resolved_config.rs::ResolvedConfig` |
| `support_expansion` | float | `0.0` | >= 0 | — | `resolved_config.rs::ResolvedConfig` |
| `support_interface_fill_holder` | string | `"traditional-support"` | — (holder of claim:support-interface-fill (packet 16)) | — | `resolved_config.rs::ResolvedConfig` |
| `support_line_width` | float | `0.0` | >= 0 (float_or_percent; 0 = auto line_width, then nozzle) | — | `resolved_config.rs::ResolvedConfig` |
| `support_object_first_layer_gap` | float | `0.2` | >= 0 | — | `resolved_config.rs::ResolvedConfig` |
| `support_remove_small_overhang` | bool | `true` | — | — | `resolved_config.rs::ResolvedConfig` |
| `support_resolution` | float | `0.0375` | >= 0 (D-P tolerance for support / interface) | — | `resolved_config.rs::ResolvedConfig` |
| `support_threshold_angle` | float | `30.0` | [0, 90] (overhang angle above which support is generated; canonical OrcaSlicer `support_threshold_angle` default (coInt 30). Legacy alias `support_overhang_angle` still resolves.) | — | `resolved_config.rs::ResolvedConfig` |
| `support_threshold_overlap` | float | `50.0` | >= 0 (default is 50%) | — | `resolved_config.rs::ResolvedConfig` |
| `support_top_z_distance` | float | `0.2` | >= 0 | — | `resolved_config.rs::ResolvedConfig` |
| `time_cost` | float | `0.0` | >= 0 (canonical coFloat, default 0.0 money/h (PrintConfig.cpp init_fff_params); prices the estimated print hour in the footer (`; printer cost = time_cost * total_time_s / 3600.0`, PnP label, DEV-260(b)); negatives rejected (DEV-260(c))) | — | `resolved_config.rs::ResolvedConfig` |
| `top_fill_holder` | string | `"rectilinear-infill"` | — (holder of claim:top-fill (packet 37)) | — | `resolved_config.rs::ResolvedConfig` |
| `top_shell_layers` | int | `3` | [1, 10] (deviates from OrcaSlicer's 4) | — | `resolved_config.rs::ResolvedConfig` |
| `accel_to_decel_enable` | bool | `true` | — (canonical coBool, default true; Klipper SET_VELOCITY_LIMIT ACCEL_TO_DECEL suffix gate) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `accel_to_decel_factor` | percent | `50` | [1, 100] (canonical coPercent, default 50, min 1, max 100; Klipper ACCEL_TO_DECEL = accel * factor / 100 integer division) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `align_infill_direction_to_model` | bool | `false` | — (canonical coBool, default false; each angle-computing fill module adds the model rotation to its fill angle (canonical Layer::make_fills)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `bed_temperature_formula` | string | `"by_highest_temp"` | — (canonical coEnum BedTempFormula (by_first_filament | by_highest_temp), default by_highest_temp; selects first-filament vs max-over-used-tools bed temperature) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `bottom_shell_thickness` | float | `0.0` | >= 0 (canonical coFloat, default 0.0 mm (disabled), min 0; bottom solid-shell projection extends past bottom_shell_layers while neighbour bottom_z - seed bottom_z < thickness - EPSILON (discover_horizontal_shells / discover_vertical_shells); denied at extruder/tool scopes) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `bottom_solid_infill_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; unconditional multiplier for BottomSolidInfill) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `bottom_surface_filament_id` | int | `0` | — (canonical coInt, 1-based tool for bottom-surface roles; 0 = inherit (wayfinder ticket 46 / P39)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `bridge_acceleration` | float_or_percent | `"50%"` | >= 0 (canonical coFloatsOrPercents nullable, default 50%, min 0; relative to outer_wall_acceleration) | base `outer_wall_acceleration` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `brim_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat (ticket 166), default 1.0, min 0, max 2; unconditional multiplier for Brim, unaffected by first_layer_flow_ratio) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `cool_plate_temp` | int | `35` | — (canonical coInts Cool Plate other-layers temp, default 35, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `cool_plate_temp_initial_layer` | int | `35` | — (canonical coInts Cool Plate initial-layer temp, default 35, range 0 to 120; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `counterbore_hole_bridging` | string | `"none"` | — (canonical coEnum CounterboreHoleBridgingOption (none | partiallybridge | sacrificiallayer), wire enum; bridges unsupported counterbore holes in PrePass::ShellClassification) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `curr_bed_type` | string | `"Cool Plate"` | — (canonical coEnum BedType (wire enum, 6 selectable plates), default Cool Plate; selects the active plate's *_plate_temp_initial_layer / *_plate_temp vector pair) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `default_acceleration` | float | `500` | >= 0 (canonical coFloats nullable, default 500 mm/s², min 0; master gate and print-path fallback) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `default_jerk` | float | `0.0` | >= 0 (canonical coFloats default 0, min 0; master gate and fallback for print/travel XY jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `default_junction_deviation` | float | `0.0` | 0 to 0.3 (canonical coFloats default 0, min 0 max 0.3; first-layer M205 J on Marlin2 only, clamped to machine_max_junction_deviation.normal) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `deretraction_speed` | float | `0.0` | — (canonical coFloats key deretraction_speed, default 0.0 mm/s; 0 and negative fall back to retract_speed() (Extruder::deretract_speed); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `emit_machine_limits_to_gcode` | bool | `true` | — (canonical coBool, default true; outer gate of GCode::print_machine_envelope (Marlin, Marlin2, RepRapFirmware only)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `enable_arc_fitting` | bool | `false` | — (canonical coBool, default false; enables G2/G3 arc fitting in the G-code emitter and the 0.2 x resolution contour tightening in classic/arachne perimeters) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `enable_power_loss_recovery` | string | `"printer_configuration"` | — (canonical coEnum printer_configuration | enable | disable, default printer_configuration; legacy 1/true/0/false accepted; Marlin2 emits M413 S1 at layer 2 and M413 S0 at end when enabled) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `eng_plate_temp` | int | `45` | — (canonical coInts Engineering Plate other-layers temp, default 45, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `eng_plate_temp_initial_layer` | int | `45` | — (canonical coInts Engineering Plate initial-layer temp, default 45, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `ensure_vertical_shell_thickness` | string | `"ensure_all"` | — (canonical coEnum EnsureVerticalShellThickness (none | ensure_critical_only | ensure_moderate | ensure_all), wire enum, default ensure_all; ensure_all runs discover_vertical_shells projection and bypasses horizontal-shell scattering, other modes run horizontal scattering) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `exclude_object` | bool | `false` | — (canonical coBool, default false; emit flavor-specific firmware object-exclusion markers (Klipper EXCLUDE_OBJECT_*, Marlin/Marlin2/RepRapFirmware M486, none for Repetier) around object runs/instances) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `extra_solid_infills` | string | `""` | — (canonical coString default empty; check_layer_id_pattern selects 1-based dynamic solid layers (N, N#K, comma-separated list)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `extruder_clearance_height_to_lid` | float | `120.0` | — (canonical coFloat `extruder_clearance_height_to_lid`, default 120 mm, min 0; vertical limit when no later instance overlaps in Y) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `extruder_clearance_height_to_rod` | float | `40.0` | — (canonical coFloat `extruder_clearance_height_to_rod`, default 40 mm, min 0; vertical limit when a later instance overlaps in Y) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `extruder_clearance_radius` | float | `40.0` | — (canonical coFloat `extruder_clearance_radius`, default 40 mm, min 0; per-hull inflation radius) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `extruder_offset` | string | `"0x0"` | — (canonical coPoints per-extruder XY offset, default 0x0; `vector_scope = "extruder"`, parsed as finite `XxY` points and subtracted from emitted XY moves) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `filament_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloats `filament_flow_ratio`, default 1.0, min 0, max 2; per-filament flow multiplier (VectorScope::Tool, ADR-0075)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `filament_map` | int-list | `[]` | — (canonical 1-based `int-list` tool -> extruder map; emptied = unauthored, so absence stays distinguishable from an authored map and defaults from the topology) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `first_layer_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, layer 0 except Brim and Skirt, includes WipeTower) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `first_layer_print_sequence` | float-list | `0` | >= 0 (canonical coInts default {0}, print-wide ordered tool indices for layer 0; ignored when shorter than the layer's distinct tool set; float-list with round-to-index (DEV-261a)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `fuzzy_skin_noise_type` | enum | `"classic"` | — (values classic/perlin/billow/ridgedmulti/voronoi/ripple; selects the claim:fuzzy-skin-generator holder (com.core.fuzzy-skin for classic plus one module per remaining value) at module-load dedup time; unknown values rejected (packet orca-feature-gaps_10)) | — | `slicer-scheduler::execution_plan::FUZZY_SKIN_NOISE_TYPE_CONFIG_KEY` |
| `gap_fill_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, GapFill) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `gcode_add_line_number` | bool | `false` | — (prefix every exported G-code line with N<line> (canonical PostProcessor.cpp::gcode_add_line_number); false = byte-identical output (wayfinder ticket 91 / P84)) | — | `run.rs::DEFAULT_GCODE_ADD_LINE_NUMBER` |
| `gcode_comments` | bool | `false` | — (canonical coBool, default false; opt-in per-entity ; filament: tool=<n> role=<label> diagnostics before each extrusion entity's first extruding move) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `gcode_label_objects` | bool | `true` | — (canonical coBool, default true; emit independent ; OBJECT_START id=... / ; OBJECT_END id=... comments around object runs/instances) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `gcode_skip_config_block` | bool | `false` | — (canonical coBool, default false; suppress the whole ; CONFIG_BLOCK_START .. ; CONFIG_BLOCK_END appendix in ThumbnailAwareSerializer) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `hot_plate_temp` | int | `45` | — (canonical coInts High Temp Plate other-layers temp, default 45, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `hot_plate_temp_initial_layer` | int | `45` | — (canonical coInts High Temp Plate initial-layer temp, default 45, range 0 to 300 (port sets min 0; canonical omits def->min); VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `idle_temperature` | int | `0` | 0 to 1500 (canonical coInts, default 0, range [0, 1500]; per-filament absolute standby temperature, 0 disables the absolute branch; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `infill_combination` | bool | `false` | — (canonical coBool default false; groups contiguous sparse-infill layers up to the combined height cap and emits them at the summed height) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `infill_combination_max_layer_height` | float_or_percent | `"100%"` | >= 0 (canonical coFloatOrPercent default 100%, min 0; capped at nozzle_diameter (PrintObject::combine_infill)) | base `nozzle_diameter` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `infill_jerk` | float | `9.0` | >= 0 (canonical coFloats default 9, min 0; seven-role is_infill print jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `initial_layer_acceleration` | float | `300` | >= 0 (canonical coFloats nullable, default 300 mm/s², min 0; first-layer print acceleration) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `initial_layer_jerk` | float | `9.0` | >= 0 (canonical coFloats default 9, min 0; layer-0 print jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `initial_layer_travel_acceleration` | float_or_percent | `"100%"` | >= 0 (canonical coFloatsOrPercents nullable, default 100%, min 0; relative to travel_acceleration; first-layer travels (ticket 166)) | base `travel_acceleration` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `initial_layer_travel_jerk` | float_or_percent | `"100%"` | >= 0 (canonical coFloatsOrPercents default 100% over travel_jerk, min 0; layer-0 travel jerk (ticket 166)) | base `travel_jerk` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `inner_wall_acceleration` | float | `10000` | >= 0 (canonical coFloats nullable, default 10000 mm/s², min 0; InnerWall / ThinWall) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `inner_wall_filament_id` | int | `0` | — (canonical coInt, 1-based tool for inner-wall roles; 0 = inherit (wayfinder ticket 46 / P39)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `inner_wall_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, InnerWall and ThinWall) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `inner_wall_jerk` | float | `9.0` | >= 0 (canonical coFloats default 9, min 0; InnerWall and ThinWall print jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `input_shaping_damp_x` | float | `0.1` | 0 to 1 (canonical coFloat damping ratio, default 0.1, range 0 to 1) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `input_shaping_damp_y` | float | `0.1` | 0 to 1 (canonical coFloat damping ratio, default 0.1, range 0 to 1) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `input_shaping_emit` | bool | `false` | — (canonical coBool, default false; inner gate of print_machine_envelope's M593 emission; false leaves output byte-identical) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `input_shaping_freq_x` | float | `0.0` | 0 to 1000 (canonical coFloat Hz, default 0, range 0 to 1000; 0 uses firmware frequency) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `input_shaping_freq_y` | float | `0.0` | 0 to 1000 (canonical coFloat Hz, default 0, range 0 to 1000; 0 uses firmware frequency) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `input_shaping_type` | string | `"Default"` | — (canonical coEnum Default | MZV | ZV | ZVD | ZVDD | ZVDDD | EI | EI2 | 2HUMP_EI | EI3 | 3HUMP_EI | DAA | Disable; Disable forces M593 F0.00) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `interface_shells` | bool | `false` | — (canonical coBool, default false; false subtracts the collective all-regions/objects union at the adjacent layer, true subtracts only the same-timeline region neighbour (self-standing bodies with the extra bottom on other material); gated by !spiral_mode in PrePass::ShellClassification) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `internal_solid_filament_id` | int | `0` | — (canonical coInt, 1-based tool for internal-solid roles; 0 = inherit (wayfinder ticket 46 / P39)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `internal_solid_infill_acceleration` | float_or_percent | `"100%"` | >= 0 (canonical coFloatsOrPercents nullable, default 100%, min 0; relative to default_acceleration; InternalSolidInfill) | base `default_acceleration` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `internal_solid_infill_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, InternalSolidInfill) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `long_retractions_when_cut` | bool | `false` | — (canonical coBools key long_retractions_when_cut, default false; published as singular [long_retraction_when_cut] (active tool) and plural [long_retractions_when_cut] (comma-separated vector) placeholders; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_max_acceleration_e` | float-list | `[]` | >= 0 (canonical coFloats {normal, stealth} pair, element min 0; unseeded (M201 E)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_max_acceleration_x` | float-list | `[]` | >= 0 (canonical coFloats {normal, stealth} pair, element min 0; unseeded so absent keys keep the envelope silent (M201 X)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_max_acceleration_y` | float-list | `[]` | >= 0 (canonical coFloats {normal, stealth} pair, element min 0; unseeded (M201 Y)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_max_acceleration_z` | float-list | `[]` | >= 0 (canonical coFloats {normal, stealth} pair, element min 0; unseeded (M201 Z)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_max_junction_deviation` | float-list | `[]` | 0 to 0.3 (canonical coFloats {normal, stealth} pair, element range 0 to 0.3; unseeded; emitted as M205 J only on Marlin2 when > 0) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_min_extruding_rate` | float-list | `[]` | >= 0 (canonical coFloats {0, 0} pair, element min 0; speed floor for non-travel moves in EstimatorLimits (M205 S)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `machine_min_travel_rate` | float-list | `[]` | >= 0 (canonical coFloats {0, 0} pair, element min 0; speed floor for travel moves in EstimatorLimits (M205 T)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `max_resonance_avoidance_speed` | float | `120.0` | >= 0 (canonical coFloat `max_resonance_avoidance_speed`, default 120.0 mm/s, GUI min 0 enforced at resolution; upper half boosts to max, above max bypasses avoidance) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `min_resonance_avoidance_speed` | float | `70.0` | >= 0 (canonical coFloat `min_resonance_avoidance_speed`, default 70.0 mm/s, GUI min 0 enforced at resolution; lower half clamps to min(speed, min), midpoint = min + (max - min) / 2) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `model_rotation_deg` | float | `0.0` | — (effective fallback 0.0; the registry row is unseeded (host-published per-object build-item Z rotation in degrees, overwriting any authored value)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `nozzle_diameter` | float | `0.4` | 0.01 to 2.0 (canonical coFloats (one per extruder), default 0.4 mm; `vector_scope = "extruder"`, carried in `ResolvedConfig::extensions`) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `nozzle_height` | float | `2.5` | — (canonical coFloat `nozzle_height`, default 2.5 mm, min 0; an object shorter than this uses the short-object clearance margin) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `nozzle_hrc` | int | `0` | [0, 500] (canonical coInt nozzle hardness override; > 0 wins over nozzle_type when GCodeProcessor::update_slice_warnings compares against required_nozzle_HRC) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `nozzle_temperature_range_high` | int | `240` | — (canonical coInts, first entry scalar-subset; fallback for a zero filament_flush_temp) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `nozzle_type` | enum | `"undefine"` | — (canonical coEnums per-extruder nozzle material (undefine, hardened_steel, stainless_steel, tungsten_carbide, brass); vector_scope = "extruder") | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `ooze_prevention` | bool | `false` | — (canonical coBool, default false; parks the inactive extruder at standby and enables the preheat backtrace) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `other_layers_print_sequence` | float-list | `0` | >= 0 (canonical coInts default {0}, print-wide ordered tool indices for layers after the first; float-list with round-to-index (DEV-261a)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `other_layers_print_sequence_nums` | int | `0` | >= 0 (canonical coInt default 0; repeat cycles for other_layers_print_sequence (0 disables); port models N full cycles of len(seq) layers after layer 0 (DEV-261b)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `outer_wall_acceleration` | float | `500` | >= 0 (canonical coFloats nullable, default 500 mm/s², min 0; OuterWall and bridge_acceleration base) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `outer_wall_filament_id` | int | `0` | — (canonical coInt, 1-based tool for outer-wall roles; 0 = inherit (wayfinder ticket 46 / P39)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `outer_wall_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, OuterWall) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `outer_wall_jerk` | float | `9.0` | >= 0 (canonical coFloats default 9, min 0; OuterWall print jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `overhang_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, applies to wall points carrying overhang_quartile) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `physical_extruder_map` | int-list | `[]` | — (canonical 0-based `int-list` logical-extruder -> physical-tool map; emptied = unauthored identity, and canonical `[0]` single-extruder default keeps AMS `T0..Tn` verbatim) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `pnp_claim_holders` | string-list | `[]` | — (omitted from CONFIG_BLOCK; explicit claim_id=module_id entries; takes precedence over legacy holders and wall/support selectors, with object/modifier/layer/paint scopes providing per-region overrides) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `pnp_disabled_modules` | string-list | `[]` | — (omitted from CONFIG_BLOCK; complete disabled module-id set; active claim holders and IR dependents fail closed with structured errors) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `post_process` | list | `[]` | — (commands run against the exported G-code in order (canonical PostProcessor.cpp::run_post_process_scripts); each gets the <output>.pp working-copy path as its final argument; empty = byte-identical output. Slice config only — a value carried by model metadata is refused (DEV-206) (wayfinder ticket 92 / P85)) | — | `run.rs::DEFAULT_POST_PROCESS` |
| `preheat_steps` | int | `1` | 1 to 10 (canonical coInt, default 1, range [1, 10]; number of backtrace steps (clamped >= 1)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `preheat_time` | float | `30.0` | 0 to 120 (canonical coFloat, default 30.0, range [0, 120] seconds; backtrace window for advance preheat M104 insertion) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `print_flow_ratio` | float | `1.0` | 0.01 to 2.0 (canonical coFloat `print_flow_ratio`, default 1.0, min 0.01, max 2.0; unconditional flow multiplier for all roles (GCode.cpp::_extrude)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `print_sequence` | enum | `"by layer"` | — (canonical coEnum `print_sequence`, default by layer; by object selects sequential-print clearance validation) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `required_nozzle_HRC` | int | `0` | [0, 500] (canonical coInts per-tool filament hardness requirement; vector_scope = "tool") | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `resonance_avoidance` | bool | `false` | — (canonical coBool `resonance_avoidance`, default false; false leaves feedrates byte-identical; true adjusts OuterWall factored speeds in the [min, max] band) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_after_wipe` | percent | `0` | — (canonical coPercents key retract_after_wipe, default 0%; clamped to 100% minus retract_before_wipe (Extruder::retract_after_wipe); VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_before_wipe` | percent | `100` | — (canonical coPercents key retract_before_wipe, default 100%; percent of retraction length performed before wipe (Extruder::retract_before_wipe); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_length_toolchange` | float | `10.0` | — (canonical coFloats key retract_length_toolchange, default 10.0 mm; pre-T<n> retract length (GCodeWriter::retract_for_toolchange); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_lift_above` | float | `0.0` | >= 0 (canonical coFloats key retract_lift_above, default 0.0 mm, min 0 (first PrintConfigDef registration; duplicate re-registration omits min); inclusive lower Z lift bound (GCodeWriter::lazy_lift/eager_lift); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_lift_below` | float | `0.0` | >= 0 (canonical coFloats key retract_lift_below, default 0.0 mm, min 0 (first PrintConfigDef registration; duplicate re-registration omits min); inclusive upper Z lift bound, 0 = unbounded (GCodeWriter::lazy_lift/eager_lift); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_lift_enforce` | string | `"all_surfaces"` | — (canonical coEnums key retract_lift_enforce, wire enum all_surfaces | top_only | bottom_only | top_and_bottom, default all_surfaces (canonical display labels All Surfaces/Top Only/Bottom Only/Top and Bottom normalize); surface gate for Z-lift (GCode::retract); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_restart_extra` | float | `0.0` | — (canonical coFloats key retract_restart_extra, default 0.0 mm; added to normal unretract length (GCodeWriter::retract); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_restart_extra_toolchange` | float | `0.0` | — (canonical coFloats key retract_restart_extra_toolchange, default 0.0 mm; added to the first unretract after a toolchange (GCodeWriter::retract_for_toolchange); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retract_when_changing_layer` | bool | `false` | — (canonical coBools key retract_when_changing_layer, default false; emit a retract on Z-changing layer transitions (GCode::change_layer); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retraction_distances_when_cut` | float | `18.0` | [10, 18] (canonical coFloats key retraction_distances_when_cut, default 18.0 mm, min 10 max 18; published as singular [retraction_distance_when_cut] and plural [retraction_distances_when_cut] (GCode::set_extruder / update_placeholder_parser_with_variant_params); VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retraction_distances_when_ec` | float | `10.0` | [0, 10] (canonical coFloats nullable key retraction_distances_when_ec, default 10.0 mm, min 0 max 10 (non-nullable port representation); published as singular [retraction_distance_when_ec] and plural [retraction_distances_when_ec]; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `retraction_minimum_travel` | float | `2.0` | — (canonical coFloats key retraction_minimum_travel, default 2.0 mm; suppress retract/unretract when attached travel XY length is below this threshold (GCode::needs_retraction); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `role_based_wipe_speed` | bool | `true` | — (canonical coBool, default true; wipe speed = current emitting role speed when true, else FeedrateConfig::wipe_speed, floored at 10 mm/s) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `scarf_angle_threshold` | int | `155` | [0, 180] (canonical coInt deg, default 155, range [0, 180]; minimum vertex arm angle for ExtrusionLoop::is_smooth) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `scarf_joint_flow_ratio` | float | `1.0` | [0.0, 2.0] (canonical coFloat, default 1.0, min 0 max 2; GCode::_extrude sloped-path flow multiplier) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `scarf_joint_speed` | float_or_percent | `"100%"` | >= 1.0 (canonical coFloatOrPercent, default 100%, min 1; caps sloped OuterWall/InnerWall speed at min(role_speed, abs(percent of role_speed or literal mm/s)); not a SPEED_KEY) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `scarf_overhang_threshold` | percent | `40` | >= 0 (canonical coPercent, default 40, min 0; overhang fraction of line width above which conditional scarf is disabled (quartile/overhang-distance approximation, see DEVIATION_LOG)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_gap` | float_or_percent | `"10%"` | >= 0 (canonical coFloatOrPercent ratio_over nozzle_diameter, default 10%, min 0; loop-end clip when not sloped, and slope front/end trim (clip_slope); denied at extruder/tool scopes) | base `nozzle_diameter` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_conditional` | bool | `false` | — (canonical coBool, default false; gates scarf on loop smoothness (scarf_angle_threshold) and overhang (scarf_overhang_threshold)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_entire_loop` | bool | `false` | — (canonical coBool, default false; when true slope_min_length is the whole loop length instead of seam_slope_min_length) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_inner_walls` | bool | `false` | — (canonical coBool, default false; enables scarf on InnerWall roles under seam_slope_type = all) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_min_length` | float | `20.0` | >= 0 (canonical coFloat mm, default 20, min 0; scarf ramp length (min with loop length)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_start_height` | float_or_percent | `"0"` | >= 0 (canonical coFloatOrPercent ratio_over layer_height, default 0 (absolute mm), min 0; starting z/e ratio of the scarf ramp, clamped below 1.0 to 0.99) | base `layer_height` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_steps` | int | `10` | >= 1 (canonical coInt, default 10, min 1; slope_max_segment_length = slope_min_length / steps via recursive midpoint subdivision) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `seam_slope_type` | enum | `"none"` | — (canonical coEnum SeamScarfType (none | external | all), default none; master gate for ExtrusionLoopSloped seam ramps (GCode::extrude_loop)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `set_other_flow_ratios` | bool | `false` | — (canonical coBool, default false; master gate for the nine role/overhang/first-layer flow ratios) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `slicing_mode` | enum | `"regular"` | — (canonical coEnum slicing_mode, default regular; PrePass::Slice fill rule (regular/even_odd = EvenOdd union, close_holes = Positive union); denied at extruder/tool scopes) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `slow_down_layers` | int | `0` | >= 0 (canonical coInt, default 0, min 0; linear ramp from initial_layer_* to role speed over the first N model layers (GCode.cpp::_extrude)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `small_area_infill_flow_compensation` | bool | `false` | — (canonical coBool, default false; enables per-segment PCHIP small-area infill flow compensation on solid roles) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `small_area_infill_flow_compensation_model` | string | `"0,0\n0.2,0.4444\n0.4,0.6145\n0.6,0.7059\n0.8,0.…"` | — (canonical coStrings `small_area_infill_flow_compensation_model`, ten (length_mm, factor) pairs joined by newlines; parsed by SmallAreaInfillFlowCompensator (Fritsch-Carlson PCHIP)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `small_perimeter_speed` | float_or_percent | `"50%"` | >= 0 (canonical coFloatsOrPercents over outer_wall_speed, default 50%, min 0; 0 = auto (outer_wall_speed * 0.5); applies to closed wall loops at or under threshold * 2 * PI) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `small_perimeter_threshold` | float | `0.0` | >= 0 (canonical coFloats default 0, min 0; radius threshold (mm) gating the small-perimeter speed on loop length <= threshold * 2 * PI; 0 disables) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `sparse_infill_acceleration` | float_or_percent | `"100%"` | >= 0 (canonical coFloatsOrPercents nullable, default 100%, min 0; relative to default_acceleration; SparseInfill) | base `default_acceleration` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `sparse_infill_filament_id` | int | `0` | — (canonical coInt, 1-based tool for sparse-infill roles; 0 = inherit (wayfinder ticket 46 / P39)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `sparse_infill_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, SparseInfill) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `spiral_finishing_flow_ratio` | float | `0.0` | [0.0, 1.0] (canonical coFloat, default 0.0, min 0 max 1; appended flat-Z transition layer ramps 100%→this ratio (default 0%)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `spiral_mode` | bool | `false` | — (canonical coBool, default false; selector that forces classic-perimeters and enables the SpiralVase post-stage) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `spiral_mode_max_xy_smoothing` | float_or_percent | `"200%"` | [0, 1000] (canonical coFloatOrPercent, default 200%, min 0 max 1000, max_literal 10 (GUI clamp), ratio_over nozzle_diameter; resolved to mm against nozzle_diameter) | base `nozzle_diameter` | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `spiral_mode_smooth` | bool | `false` | — (canonical coBool, default false; interpolates XY toward the previous layer so the spiral has no seam) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `spiral_starting_flow_ratio` | float | `0.0` | [0.0, 1.0] (canonical coFloat, default 0.0, min 0 max 1; first spiral layer ramps 0%→100% (or this ratio→100%)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `standby_temperature_delta` | int | `-5` | -1500 to 1500 (canonical coInt, default -5, range [-1500, 1500]; delta applied when the per-filament idle_temperature is 0) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `supertack_plate_temp` | int | `35` | — (canonical coInts Supertack Plate other-layers temp, default 35, range 0 to 120; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `supertack_plate_temp_initial_layer` | int | `35` | — (canonical coInts Supertack Plate initial-layer temp, default 35, range 0 to 120; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `support_base_fill_holder` | string | `"traditional-support-body"` | — (claim:support-base-fill holder per region (ADR-0076); default traditional-support-body, honeycomb selects traditional-support-body-honeycomb) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `support_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, SupportMaterial) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `support_interface_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; gated by set_other_flow_ratios, SupportInterface and SupportBaseInterface) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `support_multi_bed_types` | bool | `false` | — (canonical coBool, default false; when true, Print::validate rejects any used filament whose other-layers plate temp is 0) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `textured_cool_plate_temp` | int | `40` | — (canonical coInts Textured Cool Plate other-layers temp, default 40, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `textured_cool_plate_temp_initial_layer` | int | `40` | — (canonical coInts Textured Cool Plate initial-layer temp, default 40, range 0 to 120; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `textured_plate_temp` | int | `45` | — (canonical coInts Textured PEI Plate other-layers temp, default 45, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `textured_plate_temp_initial_layer` | int | `45` | — (canonical coInts Textured PEI Plate initial-layer temp, default 45, range 0 to 300; VectorScope::Tool) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `thumbnail_path` | string | `""` | — (absent/empty = no THUMBNAIL_BLOCK; CLI --thumbnail overrides (packet 55)) | — | `pipeline.rs::DEFAULT_THUMBNAIL_PATH` |
| `top_shell_thickness` | float | `0.6` | >= 0 (canonical coFloat, default 0.6 mm, min 0; top solid-shell projection extends past top_shell_layers while seed print_z - neighbour print_z < thickness - EPSILON (discover_horizontal_shells / discover_vertical_shells); denied at extruder/tool scopes) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_solid_infill_flow_ratio` | float | `1.0` | 0.0 to 2.0 (canonical coFloat, default 1.0, min 0, max 2; unconditional multiplier for TopSolidInfill) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_surface_acceleration` | float | `500` | >= 0 (canonical coFloats nullable, default 500 mm/s², min 0; TopSolidInfill) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_surface_expansion` | float | `0.0` | — (canonical coFloat mm, default 0.0, min 0; grows each connected island's exposed top surface by this distance (PrePass::ShellClassification) and gates inner-wall replacement under only_one_wall_top) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_surface_expansion_direction` | string | `"inward_and_outward"` | — (canonical coEnum TopSurfaceExpansionDirection (inward_and_outward | inward | outward), wire enum; filters growth to holes, past the outer edge, or both) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_surface_expansion_margin` | float | `0.0` | — (canonical coFloat mm, default 0.0, range 0 to 10; holds the expanded top surface clear of the wall band by this margin) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_surface_filament_id` | int | `0` | — (canonical coInt, 1-based tool for top-surface roles; 0 = inherit (wayfinder ticket 46 / P39)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `top_surface_jerk` | float | `9.0` | >= 0 (canonical coFloats default 9, min 0; TopSolidInfill print jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `travel_acceleration` | float | `10000` | >= 0 (canonical coFloats nullable, default 10000 mm/s², min 0; layer-1+ travels and initial_layer_travel_acceleration base) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `travel_jerk` | float | `12.0` | >= 0 (canonical coFloats default 12, min 0; layer-1+ travel jerk) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `travel_slope` | float | `3.0` | [1, 90] (canonical coFloats key travel_slope, default 3.0 deg, min 1 max 90; slope-lift lead-in angle (GCodeWriter::travel_to_xyz); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `use_firmware_retraction` | bool | `false` | — (canonical coBool key use_firmware_retraction, default false; emit G10/G11 firmware retract/unretract (GCodeWriter::_retract / unretract); VectorScope::None) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `use_relative_e_distances` | bool | `true` | — (false selects M82; serializer issues G92 E0 on mode change (packet 54)) | — | `run.rs::DEFAULT_USE_RELATIVE_E_DISTANCES` |
| `wall_generator` | string | `"classic"` | — (values classic or arachne; selects the perimeter-generator claim holder (com.core.classic-perimeters vs com.core.arachne-perimeters) at module-load time, before ResolvedConfig exists (packet 112 Step 10)) | — | `slicer-scheduler::execution_plan::DEFAULT_WALL_GENERATOR` |
| `wipe` | bool | `false` | — (canonical coBools key wipe, default false; enable wipe retrace moves during retraction (GCode::retract / Wipe::wipe); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `wipe_before_external_loop` | bool | `false` | — (canonical coBool, default false; emits a zero-extrusion inward lead-in Move before an OuterWall loop when two perimeters touch within nozzle_diameter) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `wipe_distance` | float | `1.0` | >= 0 (canonical coFloats key wipe_distance, default 1.0 mm, min 0; wipe retrace distance (Wipe::calculateWipeRetractionLengths); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `wipe_inward` | bool | `false` | — (canonical coBool, default false; offsets the loop-end wipe path toward earlier printed inner-wall support (offset_wipe_path_toward_support)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `wipe_inward_distance` | float_or_percent | `"50%"` | [0, 100] (canonical coFloatOrPercent ratio_over actual outer-wall extrusion width (paths.front().width), default 50%, min 0 max 100; emitter clamps min(requested, actual_width), literal max 2 mm) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `wipe_on_loops` | bool | `false` | — (canonical coBool, default false; emits a zero-extrusion inward Move at the end of an OuterWall loop when wall_loops > 1) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `z_hop_types` | string | `"slope"` | — (canonical coEnums key z_hop_types, enum auto | normal | slope | spiral, default slope (Auto Lift/Normal Lift/Slope Lift/Spiral Lift normalize); Z-hop shape selector (GCode::to_lift_type); VectorScope::Extruder) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `z_offset` | float | `0.0` | — (canonical coFloat key z_offset, default 0.0 mm; additive shift applied to every emitted Z coordinate (GCode::_do_export / change_layer); VectorScope::None) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `zaa_dont_alternate_fill_direction` | bool | `false` | — (canonical coBool default false; disables alternating fill direction when ZAA is enabled) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `zaa_enabled` | bool | `false` | — (canonical coBool default false; enables Z-layer contouring (ZAA) in com.core.z-anti-aliasing) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `zaa_min_z` | float | `0.05` | 0 to 100 (canonical coFloat mm [0, 100] default 0.05; minimum Z-layer height and slicing-plane control) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
| `zaa_minimize_perimeter_height` | float | `35.0` | 0 to 90 (canonical coFloat deg [0, 90] default 35.0; slope threshold for top-surface perimeter height reduction (0 disables)) | — | `resolved_config.rs::HOST_RUNTIME_KEYS` |
<!-- END GENERATED: host-speeds -->

**Support filament selection:** `support_filament` and
`support_interface_filament` are host-registered `int` keys with minimum `0`,
following canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`). They
carry Orca's authored 1-based selection: `2` (including the string `"2"` at
ingestion) selects runtime tool `1`. Missing or zero selections retain the
host's default tool `0`. Their registry defaults are absent, so resolution does
not manufacture a selection override. Registration is in `HOST_RUNTIME_KEYS`
(`crates/slicer-ir/src/resolved_config.rs`); the host reads the resolved global
map through `resolved_host_options` and `parse_support_tool_selection`
(`crates/slicer-runtime/src/run.rs`), then routes body and interface paths in
`assemble_ordered_entities_with_support_identities`
(`crates/slicer-runtime/src/layer_executor.rs`).

`filament_ironing_speed > 0.0` overrides `ironing_speed` for the `Ironing` role.
The four `overhang_*_4_speed` keys all-zero short-circuits the overhang
classifier for byte-identical pre-packet-57 output.

**Overhang speed key consumption (Packet 88):** the four `overhang_*_4_speed`
keys are still REGISTERED on `feedrate.rs::FeedrateConfig` (table above)
so host-side fallback resolution stays trivial, but the active CONSUMER
is the `overhang-classifier-default` FinalizationModule
(`modules/core-modules/overhang-classifier-default/`) — see ADR-0008.
The module reads each point's prepass-stamped `overhang_distance_mm`, gated
on `overhang_quartile.is_some()`, then interpolates the six `speed_sections`
from `OVERHANG_OVERLAP_LEVELS {90, 75, 50, 25, 13, 0}`, rounds and clamps
the result to the role reference speed, and emits one
`EntityMutation::SetPointSpeedFactors` per entity. The former whole-entity
speed-factor mutation is gone. The host's `overhang_classifier::classify_layers`
prepass stamps the point annotations; it does NOT read the speed keys. Treat
the source column above as "registration site"; treat ADR-0008 as the
authoritative pointer to the consumer.

**Consume-only-when-read (ticket 20, 2026-10-21):** `classic-perimeters` and
`arachne-perimeters` now also declare these five keys so their per-layer
`run_perimeters` can read the classifier's own liveness predicate through
`slicer_sdk::config_predicates::overhang_annotations_consumed`. When the
predicate is false (the matched jobs: `enable_overhang_speed=true` with all
four bands at their `0.0` default), the generators skip both per-vertex
annotation queries and emit `None` for `overhang_quartile` and
`overhang_distance_mm` (`PathAnnotationMode::Unconsumed`); when it is true, the
pre-ticket stamps are produced unchanged.

<!-- VERIFY: this section previously documented a `union_paint_regions_at_harvest`
     bool key (default true) on a `paint-segmentation` scope, plus a
     `docs/02_ir_schemas.md` §"Harvest Strategy" cross-reference. Neither exists:
     the key has zero hits under `crates/`, there is no `paint-segmentation`
     module (paint segmentation is host-native in
     `crates/slicer-core/src/algos/paint_segmentation/`), and no "Harvest
     Strategy" section exists in `02_ir_schemas.md`. The `SemanticRegion` type it
     referenced was deleted with `PaintRegionIR` in packet 95. Removed as
     fabricated/retired. -->

## Deviations from OrcaSlicer (generated)

Generated keys whose numeric or boolean default differs from the matching key in
`docs/ORCA_CONFIG_REFERENCE.md` (the upstream snapshot). Everything else matches
upstream or has no upstream equivalent.

If `docs/ORCA_CONFIG_REFERENCE.md` is missing or parses to zero key rows, `cargo xtask gen-config-docs --check` exits 2 instead of rendering the no-deviation line `_No numeric default deviates from the OrcaSlicer reference._`.

<!-- BEGIN GENERATED: orca-deviations (cargo xtask gen-config-docs) -->
| Key | Owner | Pinch 'n Print default | OrcaSlicer default |
|---|---|---|---|
| `brim_width` | `skirt-brim` | `8.0` | `0.0` |
| `filament_max_volumetric_speed` | `machine-gcode-emit` | `0.0` | `2.0` |
| `filament_max_volumetric_speed` | `resolved_config.rs::ResolvedConfig` | `0.0` | `2.0` |
| `filter_out_gap_fill` | `classic-perimeters` | `0.5` | `0.0` |
| `filter_out_gap_fill` | `infill-gap-fill` | `0.5` | `0.0` |
| `precise_outer_wall` | `arachne-perimeters` | `false` | `1.0` |
| `precise_outer_wall` | `classic-perimeters` | `false` | `1.0` |
| `printable_height` | `resolved_config.rs::ResolvedConfig` | `250.0` | `100.0` |
| `skirt_distance` | `skirt-brim` | `3.0` | `2.0` |
| `skirt_loops` | `skirt-brim` | `6` | `1.0` |
| `slowdown_for_curled_perimeters` | `overhang-classifier-default` | `false` | `1.0` |
| `support_angle` | `traditional-support` | `60.0` | `0.0` |
| `support_angle` | `traditional-support-body` | `60.0` | `0.0` |
| `support_angle` | `traditional-support-body-grid` | `60.0` | `0.0` |
| `support_angle` | `traditional-support-body-honeycomb` | `60.0` | `0.0` |
| `support_angle` | `traditional-support-interface-grid` | `60.0` | `0.0` |
| `support_interface_spacing` | `traditional-support` | `0.4` | `0.5` |
| `support_interface_spacing` | `traditional-support-body` | `0.4` | `0.5` |
| `support_interface_spacing` | `traditional-support-body-grid` | `0.4` | `0.5` |
| `support_interface_spacing` | `traditional-support-body-honeycomb` | `0.4` | `0.5` |
| `support_interface_spacing` | `traditional-support-interface-grid` | `0.4` | `0.5` |
| `support_interface_spacing` | `tree-support` | `0.4` | `0.5` |
| `support_interface_spacing` | `tree-support-planner` | `0.4` | `0.5` |
| `support_interface_top_layers` | `traditional-support-planner` | `2` | `3.0` |
| `support_interface_top_layers` | `tree-support-planner` | `2` | `3.0` |
| `support_speed` | `traditional-support` | `50.0` | `80.0` |
| `support_speed` | `tree-support` | `50.0` | `80.0` |
| `top_shell_layers` | `resolved_config.rs::ResolvedConfig` | `3` | `4.0` |
| `top_surface_speed` | `rectilinear-infill` | `60.0` | `100.0` |
| `tree_support_branch_angle` | `tree-support-planner` | `45.0` | `40.0` |
| `tree_support_branch_distance` | `tree-support-planner` | `1.0` | `5.0` |
| `wipe_tower_x` | `machine-gcode-emit` | `10.0` | `15.0` |
| `wipe_tower_x` | `wipe-tower` | `10.0` | `15.0` |
| `wipe_tower_y` | `wipe-tower` | `10.0` | `220.0` |
<!-- END GENERATED: orca-deviations -->

---

## Print speeds (packet 52, 57)

The per-role speed keys and their defaults are in the generated
**Host-registered config keys** table above (authoritative, mirrored from
`FeedrateConfig::default()`). This section previously hand-listed them and had
drifted 15 of 26 defaults away from the code.

---

## Cooling and fan (packet 53)

Keys consumed by the `part-cooling` finalization-stage module
(`modules/core-modules/part-cooling/`). Defaults and ranges are in the generated
**Module-owned config keys** table above (module `part-cooling`). Behaviour:
`enable_overhang_bridge_fan` modulates the fan on overhang quartiles 3–4;
`slow_down_for_layer_cooling` reduces speed toward `slow_down_min_speed` when a
layer's print time falls below `slow_down_layer_time`.

---

## Support (packet 31b + packet 28/30)

Keys split across the `tree-support-planner` and `tree-support` core modules.
Defaults and ranges are in the generated **Module-owned config keys** table
above (modules `tree-support-planner`, `tree-support`). Note `support_layer_height_mm
= 0.0` means "use the model layer height".

**Tree support family configuration (packet 221).** `support_family` is the
canonical per-region family selector: values starting with `tree*` or `hybrid*`
select the tree family, `normal*`/`classic*` the traditional family (absent
defaults to traditional). It drives which `tree-support-planner`/`tree-support`
pair serves each region (see `docs/04_host_scheduler.md` § "Planner-Renderer
Pairing").

**Traditional support base-pattern selection.** `support_base_pattern` is not a
recognized input. Algorithm-selecting alternatives are holder-only (ADR-0076):
`support_base_fill_holder` selects the `claim:support-base-fill` body holder,
defaulting to `traditional-support-body` (constant-angle rectilinear scan fill)
and accepting `traditional-support-body-grid` (rectilinear scan fill alternating
`support_angle` on even support layers and `support_angle + 90°` on odd ones),
or `traditional-support-body-honeycomb` (pure clipped honeycomb walls, connected
after the `Layer::Support` stage by `support-linker`). Imported configs carrying
`support_base_pattern` warn-drop it without altering holder selection. Remaining
support pattern axes are tracked by ticket 213.

---

## Extrusion mode (packet 54)

`use_relative_e_distances` (default `true` = M83) is in the generated
**Host-registered config keys** table above. `false` selects M82; the serializer
issues `G92 E0` on mode transition and layer reset.

---

## Retraction mode (packet 34)

`retract_mode` (enum, default `"gcode"`, values `"gcode"` / `"firmware"`;
`path-optimization-default`) is in the generated **Module-owned config keys**
table above.

- `"gcode"` → inline `G1 E-<length> F<speed>` retract / `G1 E<length> F<speed>` unretract.
- `"firmware"` → `G10` / `G11`. Length and speed remain in IR for diagnostics
  but are not serialized.

---

## G-code preamble (packet 55)

The user config keys here are `thumbnail_path` (default `""`) and `thumbnails`
(packet 173; raw-config string, never a module-manifest key). Both are in the
generated **Host-registered config keys** table above / the CONFIG_BLOCK:

- An absent/empty `thumbnail_path` emits no thumbnail block; the `--thumbnail
  <PATH>` CLI flag overrides it (CLI wins). `thumbnail_path` is invocation-time
  only and is stripped before the CONFIG_BLOCK is written.
- `thumbnails` (packet 173) is a case-insensitive comma-separated `WxH/EXT`
  list selecting the entries the block contains. Accepted extensions: `PNG`,
  `JPG`/`JPEG` (aliases of one format), `QOI`, `BTT_TFT`, and `COLPIC`; a
  malformed entry (e.g. `48x/PNG`, `48x48`, or `48x48/BMP`) is rejected with an
  error naming the offending entry verbatim, and the pipeline surfaces that
  error instead of emitting a thumbnail block. When the key is absent, exactly
  one PNG entry at the source PNG's own dimensions is emitted (source bytes
  passed through). `thumbnails` **remains in the CONFIG_BLOCK** (unlike
  `thumbnail_path`, which is stripped), and entry order in the block follows
  the order of specs in the string, default entry first when the key is absent.
  The `--thumbnail <PATH>` CLI flag supplies the single source PNG; all
  requested sizes/formats travel in this key and are rendered PNP-side
  (fork-facing deviation `D-173-THUMBNAIL-SINGLE-PNG`).

Each entry is framed per the packet-173 wire format — `; <tag> begin <W>x<H>
<len>` / `; <tag> end` with `; `-prefixed base64 lines wrapped at 78 columns —
replacing the packet-55 bare-base64 `THUMBNAIL_BLOCK_*` chunks (76 chars/line);
the outer `; THUMBNAIL_BLOCK_START` / `; THUMBNAIL_BLOCK_END` sentinels are
retained. See `docs/02_ir_schemas.md` for the full per-entry envelope format.

The G-code header also emits `; filament_diameter`, `; filament_density`, and
`; max_z_height` comment lines, but **these are not user config keys** — there is
no `config_source` key for them:

- `filament_diameter` / `filament_density` are emitter constants
  (`1.75 mm` / `1.24 g·cm⁻³`) on `DefaultGCodeEmitter`
  (`FeedrateConfig` in `crates/slicer-ir/src/feedrate.rs`), overridable only programmatically
  via `with_filament_config(...)`. Wiring them to config keys is a future
  enhancement, not a current capability.
- `max_z_height` in the header is the **computed** top-layer Z (with fallback
  floor `max_z_height_floor_mm = 256.0`), not a settable key.

See `docs/02_ir_schemas.md` "G-code envelope blocks" for the full envelope format.

---

## Custom G-code injection points
<!-- anchor: custom-gcode-injection-points -->

The `machine-gcode-emit` module registers twelve custom-G-code injection points:
`machine_start_gcode`, `before_layer_change_gcode`, `time_lapse_gcode`,
`layer_change_gcode`, `machine_end_gcode`, `filament_end_gcode`,
`change_filament_gcode`, `filament_start_gcode`,
`change_extrusion_role_gcode`, `filament_change_extrusion_role_gcode`,
`process_change_extrusion_role_gcode`, and `printing_by_object_gcode`. Their
defaults and types are in the generated **Module-owned config keys** table above. Each value is a single-pass
template using square-bracket placeholders such as `[key]`.

At a layer boundary, the canonical emission order is the reserved tags
`;LAYER_CHANGE`, `;Z:`, and `;HEIGHT:`, followed by
`before_layer_change_gcode`, `time_lapse_gcode`, and
`layer_change_gcode`, in that order. `machine_start_gcode` is emitted before
the first layer, and `machine_end_gcode` is emitted after the last layer.

For a toolchange, the injection order is
`filament_end_gcode` -> `change_filament_gcode` -> `T<n>` ->
`filament_start_gcode`. Thus the tool-select command sits between
`change_filament_gcode` and `filament_start_gcode`; it does not precede all
three injection points.

For an extrusion-role change, the order is
`change_extrusion_role_gcode` -> `filament_change_extrusion_role_gcode` ->
`process_change_extrusion_role_gcode` -> `;TYPE:<label>`. All three role
injection points are emitted before the `;TYPE:` raw marker.

Under `print_sequence = "by object"` (packet `orca-feature-gaps_59`),
`printing_by_object_gcode` is emitted at every transition between object
instances. That is immediately before each `;OBJECT:<id>` marker after the
first, after the emitter's boundary retract, lift and travel, matching canonical
`GCode::_do_export`. The block order is the automatic bed temperature
(`M140 S<bed> ; set bed temperature`, de-duplicated against the bed writer state),
then the automatic nozzle temperature (`M104 S<t> ; set nozzle temperature`, with
`T<n>` when several extruders are used, and `G10` under RepRapFirmware), then the
resolved template. A template line that sets the bed (`M140`/`M190`) or the
nozzle (`M104`/`M109`, plus `G10 S..` under RepRapFirmware) suppresses the
matching automatic line (canonical `custom_gcode_sets_temperature`). The point
never fires under `"by layer"` or with a single instance.

The template semantics are pinned by `H-GCODE-TEMPLATE`
(`docs/testing/properties.md#h-gcode-template`): single-pass left-to-right
substitution, no rescan of substituted values, unresolved keys left verbatim and
reported sorted/deduplicated, an empty `List` renders as an empty string and a
`List` recurses on its first renderable element, and unknown placeholders are
warned about and passed through (canonical throws). The cooling/overhang/skirt/
wipe-tower module-owned keys are pinned by `H-COOLING`, `H-OVERHANG-SPEED`,
`H-SKIRT-BRIM` and `H-WIPE-TOWER`.

Placeholder availability is site-specific. The common layer context is
available as `[layer_num]`, `[layer_z]`, and `[max_layer_z]` at
`before_layer_change_gcode`, `time_lapse_gcode`, `layer_change_gcode`, and
`machine_end_gcode`. It is also available at each toolchange and role site as
specified below; it is not available at `machine_start_gcode` or
`printing_by_object_gcode`.

`[current_object_idx]` is bound at **every** site, so the rows below omit it. It
is canonical persistent parser state (`GCode::_do_export`): `0` from export start
(including `machine_start_gcode`), then the zero-based index of the instance
being entered, from each by-object transition onward. That covers the instance's
layer and toolchange sites and `machine_end_gcode`. It stays `0` throughout a
by-layer print.

| Injection point | Available placeholders |
| --- | --- |
| `machine_start_gcode` | none |
| `before_layer_change_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]` |
| `time_lapse_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]` |
| `layer_change_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]` |
| `machine_end_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]` |
| `filament_end_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]`, `[filament_extruder_id]` (the old tool) |
| `change_filament_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]`, `[previous_extruder]`, `[next_extruder]`, `[toolchange_count]` |
| `filament_start_gcode` | `[layer_num]`, `[layer_z]`, `[max_layer_z]`, `[filament_extruder_id]` (the new tool) |
| `change_extrusion_role_gcode` | `[layer_num]`, `[layer_z]`, `[extrusion_role]`, `[last_extrusion_role]` |
| `filament_change_extrusion_role_gcode` | `[layer_num]`, `[layer_z]`, `[extrusion_role]`, `[last_extrusion_role]` |
| `process_change_extrusion_role_gcode` | `[layer_num]`, `[layer_z]`, `[extrusion_role]`, `[last_extrusion_role]` |
| `printing_by_object_gcode` | `[current_object_idx]` (the instance being entered: `1`, `2`, …) |

At the three role sites, `[layer_num]` is N+1, where N is the current layer
index. At every other site, including all toolchange sites, `[layer_num]` is N.
The `[filament_extruder_id]` at `filament_end_gcode` identifies the old tool;
at `filament_start_gcode` it identifies the new tool. The role sites do not
provide `[max_layer_z]`.

Toolchange sites may run **before the first layer begins** (canonical
`set_extruder` calls during start G-code observe no layer yet). In that case
`[layer_num]` follows the canonical pre-layer value of **-1**; implementations
must not assume a layer context exists during start-G-code toolchanges.

When a per-site variable is unavailable, its placeholder remains verbatim, the
run returns `Ok`, and exactly one warning names the config key and injection
site. The unresolved bracketed text is therefore emitted unchanged rather than
aborting the slice (packet 186's warn-and-pass policy — an unresolved
placeholder is not a slice error).

For **list-valued configuration** (real 3MF input supplies per-extruder
settings as vectors, e.g. `nozzle_diameter` arrives as `['0.4']`), the
placeholder engine renders the **first element** of the list, recursively
(packet 186). An **empty** list supplies no value: the key stays out of the
lookup, the placeholder remains verbatim, and it is included in the aggregated
warning — it is **not** replaced with an empty string (`M104 S[nozzle_temperature]`
must never collapse to `M104 S`).

### Not implemented

These canonical injection points are not reachable through the PnP pipeline:

- `file_start_gcode` — the canonical point is emitted above `; HEADER_BLOCK_START`, but `DefaultGCodeSerializer::serialize_gcode` writes the header block before post-pass commands; the nearest serializer point is after `; HEADER_BLOCK_END`.
- `wrapping_detection_gcode` — it is gated by canonical `enable_wrapping_detection`, which has no PnP configuration or emission path.
- `machine_pause_gcode` — it is tied to per-print-Z `CustomGCode::PausePrint`, which PnP does not model.
- `template_custom_gcode` — it is tied to per-print-Z `CustomGCode::Template`, which PnP does not model.

Per `docs/adr/0051-gcode-marker-contract-ownership.md` (amendment recorded as
`D-285-ADR-0051-AMENDED` in `docs/DEVIATION_LOG.md`), the same warn-and-pass
policy covers a malformed `;LAYER_CHANGE` marker — one not followed within two
commands by a `;Z:` marker — at the layer-scoped injection sites. The
`machine-gcode-emit` walk reuses the prior layer Z (or, for layer 1, layer 1's
own initial Z context) and surfaces the malformed stream with one
`ERR_MALFORMED_LAYER_MARKER` warning. This is the documented fallback, not a
coincidental behaviour.

---

## Slicing precision (packet 60)

The host precision keys (`gcode_resolution`, `infill_resolution`,
`support_resolution`, `min_segment_length`, `gcode_xy_decimals`,
`slice_closing_radius`) carried on `ResolvedConfig` are in the generated
**Host-registered config keys** table above; `perimeter_arc_tolerance` is
module-owned (`classic-perimeters`; the fake `arachne-perimeters` module was
deleted in P108) and appears in the generated **Module-owned config keys**
table. Defaults / all-zero short-circuit
to byte-identical pre-packet-60 output.

See `docs/02_ir_schemas.md` "Polyline simplification and precision" for the
per-role tolerance dispatch table.

---

## Multi-layer shell thickness (packet 35)

`top_shell_layers` / `bottom_shell_layers` are in the generated
**Host-registered config keys** table above (`top_shell_layers` deviates from
OrcaSlicer's `4` — see the generated **Deviations from OrcaSlicer** table). They
set the top/bottom-surface classification windows in `classify_region_surfaces`;
per-region override is automatic via `RegionMapIR.entries[*].config` once
`RegionMapping` runs.

---

## Fill-role claims (packet 37)

Four `ResolvedConfig` keys — `top_fill_holder`, `bottom_fill_holder`,
`bridge_fill_holder`, `sparse_fill_holder` (each default `"rectilinear-infill"`)
— select the holder module for the corresponding fill-role claim. They are in
the generated **Host-registered config keys** table above. Each accepts any
loaded module that declares `holds = ["<role>-fill"]`. See
`docs/04_host_scheduler.md` validation pass 2 for conflict-resolution rules.
Per-region overrides are supported via `RegionMapIR.entries[*].config`.

---

## Authored coloring (packet 226)

| Key | Type | Default | Range | Source |
|---|---|---|---|---|
| `fill_authored_coloring` | string-list | `[]` | — (fill-role claim IDs permitted to author per-path tool indices; ADR-0058) | `resolved_config.rs::ResolvedConfig` |

`fill_authored_coloring` lists fill-role claim IDs — the four `FILL_CLAIM_IDS`
(`crates/slicer-scheduler/src/validation.rs`): `claim:top-fill`,
`claim:bottom-fill`, `claim:bridge-fill`, `claim:sparse-fill`, written exactly
as they appear in a manifest's `[claims] holds` — whose holder module is allowed
to set `ExtrusionPath3D.tool_index` for that region. It is not in the generated
**Host-registered config keys** table above, because that table's lock test
(`host_keys_doc_lock_tdd`) ties every generated host row to a scalar
`ResolvedConfig` default; it is a `cli` key on `ResolvedConfig` like the
`*_fill_holder` keys, and per-region overrides are supported via
`RegionMapIR.entries[*].config` — the same path as `sparse_infill_density`.

This key is **one half of a two-sided grant**. The module must *also* disclose
the capability claim `claim:authored-coloring` in its manifest (see
`docs/03_wit_and_manifest.md`'s `claim:authored-coloring` row). Either side
missing denies the grant: an undisclosed module gains nothing from being listed
here, and a disclosing module gains nothing until an operator lists its fill-role
claim for the region.

The default is the empty list, which means **deny** — out of the box no module
can author per-path tooling until an operator opts a fill role in.

The failure mode is a **silent strip, never an error**: when the grant is absent
— or the authored index is out of range against `tool-count` — the host resets
`tool_index` to `None` at the marshal/commit boundary and resolves the region
tool exactly as before. Nothing is logged as a config error and no slice fails.

See `docs/adr/0058-authored-coloring-per-path-tool-carrier.md` for the full
contract.

---

## Multimaterial: interlocking beams (packet 52)

`com.core.interlocking-beams` runs on `PrePass::SlicePostProcess` and reads the six
canonical `interlocking_*` keys. `interlocking_beam` is the only host-owned typed
key (declared in `ResolvedConfig`, `coBool`, default `false`, `omit_from_config_block:
true`, no module default); the other five are module-owned `[config.schema]`
extensions on `com.core.interlocking-beams`:

| Key | Owner | Type | Default | Meaning |
| --- | --- | --- | --- | --- |
| `interlocking_beam` | Host (`ResolvedConfig`) | bool | `false` | Enable interlocking beams; also suppresses the host Phase-5 width-limiting driver. |
| `interlocking_beam_width` | `com.core.interlocking-beams` | float (mm) | `0.8` | Beam width; XY voxel cell pitch is `2 * beam_width`. |
| `interlocking_beam_layer_count` | `com.core.interlocking-beams` | int | `2` | Layers per beam; beam orientation alternates 90° every this many layers. |
| `interlocking_depth` | `com.core.interlocking-beams` | int | `2` | Interface dilation depth in beam cells. |
| `interlocking_orientation` | `com.core.interlocking-beams` | float (deg) | `22.5` | Rotation of the beam lattice. |
| `interlocking_boundary_avoidance` | `com.core.interlocking-beams` | int | `2` | Cells of air-boundary avoidance; `0` disables air filtering and thin-area handling. |

The module also co-declares the host-owned wall-width readers `line_width`,
`nozzle_diameter` (`vector_scope = "extruder"`), and `outer_wall_line_width` (no
module defaults) to resolve `ExtrusionRole::OuterWall` through
`slicer_core::flow::resolve_role_width`. No invented bounds are enforced at config
resolution (ticket 113); degenerate values are no-ops at the module gate. Per-object
overrides are not yet plumbed through the shared slice-postprocess config-view
(DEV-247). The canonical `mmu_segmented_region_max_width` and
`mmu_segmented_region_interlocking_depth` Phase-5 keys remain unchanged.

## Override namespaces

Three structural namespaces are recognised at runtime (see
`docs/02_ir_schemas.md` IR 5 "Config Key Namespaces" and IR 3 "Config
Precedence Rules").

| Namespace | Packet | Override target |
|---|---|---|
| `object_config:<object_id>:<key>` | 35a | Per-object override for a single `ObjectId`. |
| `paint_config:<semantic>:<key>` | 51 | Per-paint-semantic override; applies during `PrePass::RegionMapping`. |
| `tool_config:<tool_index>:<key>` | 125 | Per-tool/extruder override keyed by integer `tool_index`; applied last (highest precedence) by `resolve_per_tool_configs` (`crates/slicer-scheduler/src/config_resolution.rs`). |

Precedence (lowest → highest):

```
global < object_config:<id>:<key> < paint_config:<semantic>:<key> < tool_config:<idx>:<key>
```

The `<semantic>` segment is `PaintSemantic::key()` — see `02_ir_schemas.md`
§ "PaintSemantic key registry (Normative)" for the single owner
(`BUILTIN_PAINT_SEMANTIC_KEYS` in `crates/slicer-ir/src/paint_wire.rs`): the
four built-in keys, or the inner string verbatim for a community
`PaintSemantic::Custom(s)`. Hyphenated and PascalCase spellings are not
aliases.

---

## Walls (packet 104)

Keys consumed by `classic-perimeters` to gate single-wall reduction on specific layer types (the fake `arachne-perimeters` module was deleted in P108; a real Arachne implementation landed under P110+P112, and packet 148 registers `precise_outer_wall`, `wall_sequence`, and `seam_candidate_angle_threshold_deg` on `arachne-perimeters` for parity with `classic-perimeters`). Packet 149 re-publishes `only_one_wall_top` on `arachne-perimeters` and adds `min_width_top_surface` to both perimeter manifests. Defaults and source-of-truth live in the respective module manifests under `modules/core-modules/<name>/<name>.toml`.

| Key | Type | Default | Range | Module(s) |
|---|---|---|---|---|
| `only_one_wall_top` | bool | `false` | — | `classic-perimeters`, `arachne-perimeters` |
| `only_one_wall_first_layer` | bool | `false` | — | `classic-perimeters` |
| `outer_wall_line_width` | float_or_percent | `0` (auto sentinel → `1.125 × nozzle_diameter`) | [0.0, 2.0] | `classic-perimeters`, `arachne-perimeters` |
| `inner_wall_line_width` | float_or_percent | `0` (auto sentinel → `1.125 × nozzle_diameter`) | [0.0, 2.0] | `classic-perimeters`, `arachne-perimeters` |
| `precise_outer_wall` | bool | `false` | — | `classic-perimeters`, `arachne-perimeters` |
| `detect_thin_wall` | bool | `true` | — | `classic-perimeters` |
| `filter_out_gap_fill` | float | `0.5` | [0.0, 5.0] | `classic-perimeters` |
| `seam_candidate_angle_threshold_deg` | float | `30.0` | [0.0, 180.0] | `classic-perimeters`, `arachne-perimeters` |
| `wall_sequence` | string | `"InnerOuter"` | `OuterInner`, `InnerOuter`, `InnerOuterInner` | `classic-perimeters`, `arachne-perimeters` |
| `min_width_top_surface` | float_or_percent | `"0.0"` (gate off; upstream default `300%`) | base: `inner_wall_line_width` | `classic-perimeters` |
| `min_width_top_surface` | float_or_percent | `"0.0"` (code fallback: filter disabled; upstream default `300%`) | base: `preferred_bead_width_outer` | `arachne-perimeters` |

**`only_one_wall_top`** — when `true`, the perimeter generator reduces walls on top solid surfaces. **Packet 185 (AC-10)** redefined the topmost branch: `top_shell_index() == Some(0)` **unconditionally** forces exactly one wall on the topmost top sub-area (canonical `process_classic`'s topmost `loop_number = 0`), with no `min_width_top_surface` gate. Non-topmost top sub-areas (`top_shell_index() == Some(N>0)`) apply the `min_width_top_surface` threshold module-locally (following `emit_only_one_wall_top_second_pass` in `arachne-perimeters`); the generic `split_top_surfaces` in `crates/slicer-core/src/top_surface_split.rs` keeps its current signature and behavior. On non-top layers (`top_shell_index() == None`) the key is a no-op. Classic's infill-overlap selection (AC-11) is: `top_bottom_infill_wall_overlap` is selected on layer 0 or on topmost regions (`top_shell_index() == Some(0)`); for all other regions `infill_wall_overlap` is selected.

**`only_one_wall_first_layer`** — when `true`, the perimeter generator emits a single outer wall on the first layer of the print (layer index 0).

**`outer_wall_line_width`** — extrusion width for the outermost wall loop. Overrides the module-level `line_width` for outer walls only; allows a narrower outer wall for surface detail without affecting inner walls.

**`inner_wall_line_width`** — extrusion width for all inner wall loops. Overrides `line_width` for inner walls only.

**Serializer header width defaults (packet 182).** When the G-code serializer
(`DefaultGCodeSerializer`) is built with no resolved width override, its
header-comment fallback reports `; outer_wall_line_width = 0.4` and
`; inner_wall_line_width = 0.4`, matching the pipeline's `legacy_line_width`
(`0.4` mm) fallback. These are **serializer defaults, not per-slice
resolved-width reporting** — the header stays config-blind and is not wired to
the resolved widths; it simply reports the value the pipeline falls back to.

**Packet 184 (wall-width type parity, classic half).** Both keys on `classic-perimeters` are retyped `float_or_percent` with `unit = "mm"`, `ratio_over` the nozzle diameter, `max = 2.0`, and `min` lowered from `0.1` to `0.0` — the lowered floor exists so the canonical auto sentinel is accepted, because scalar range checks run against the raw *unresolved* magnitude. Width resolution happens through the shared `resolve_role_width` resolver (packet 185, below); an explicit value `> 0.0` is used as-is (an explicit mm float, or a percent of nozzle diameter), and a resolved value of exactly `0` is OrcaSlicer's **auto sentinel** — canonical `Flow.cpp::new_from_config_width` routes `0` to `Flow.cpp::auto_extrusion_width`, which returns `1.125 × nozzle_diameter` for both `frExternalPerimeter` and `frPerimeter`.

The `nozzle_diameter` read is hoisted **above** both width reads and its own fallback is `legacy_line_width` (previously `inner_wall_line_width`), breaking a read cycle between the nozzle key and the widths it now feeds.

### Shared width resolver precedence (packet 185)

`resolve_role_width` (`crates/slicer-core/src/flow.rs`) is the single context-aware
resolver consumed by all five width-consuming core modules (`classic-perimeters`,
`arachne-perimeters`, `rectilinear-infill`, `gyroid-infill`, `lightning-infill`).
The normative precedence chain (locked):

1. **`bridge_line_width`** first — a positive configured `bridge_line_width` wins on a bridge context, even on the first layer;
2. else a positive **`initial_layer_line_width`** on the first layer;
3. else the **role width** (the canonical role-keyed key — see the role map below);
4. a role width of exactly **`0`** (the auto sentinel) falls back to **`line_width`**;
5. a zero `line_width` falls back to **auto width** = `1.125 × nozzle_diameter`.

Role-keyed mapping: `BottomSolidInfill` (and `InternalSolidInfill`) → `internal_solid_infill_line_width`; `SparseInfill` → `sparse_infill_line_width`; `TopSolidInfill` → `top_surface_line_width`; there is **no** bottom-specific width key. `BottomSolidInfill`'s canonical key resolution is therefore `internal_solid_infill_line_width` except for the first-layer/bridge overrides above. Resolution covers **geometric widths/spacing only** — canonical top/bottom/internal-solid flow-ratio controls are excluded (deferred as `DEV-102`). An explicit `0.4` remains exactly `0.4`; only absent/zero keys route through the auto sentinel. Defaults moved to the `0` auto sentinel (AC-5), including global `line_width`; the key rename `first_layer_line_width` → `initial_layer_line_width` (AC-4) keeps a scheduler-side legacy alias that rejects profiles specifying both names (AC-N1). Percent/`FloatOrPercent` values are transported through `ResolvedConfig.extensions` un-resolved (TASK-303).

Two residuals were tracked as one shared wall-width/percent-transport residual in `docs/DEVIATION_LOG.md`:

1. **Closed by packet 185 (AC-5 and closure-note items 3/5/6):** the `0.4` mm manifest/absent-key fallback is **gone** — Classic, Arachne, rectilinear, gyroid, and lightning absent width keys now use the canonical auto-`0` sentinel, resolving to `1.125 × nozzle_diameter` (0.675 mm at nozzle 0.6), identical to the explicit-zero case; the earlier `[FWD-1]` decision ("keep legacy 0.4 for absent keys") was superseded. An explicit `0.4` remains explicit. See the ADR-0043 amendment.
2. **Ingestion residual:** no live slice could carry a `Percent` / `FloatOrPercent` value end-to-end because the config **parser** discarded what `parse_percent_default` parsed (`parse_config_field_entry` invoked it as a bare validation statement). **Closed by packet 185 (TASK-303):** `parse_config_field_entry` now retains the parsed `ConfigValue` on `ConfigFieldEntry::parsed_default`, and scheduler config resolution threads it into `ResolvedConfig.extensions`, so a percent-typed flow key with a schema default reaches a live slice unchanged. `ResolvedConfig::to_config_map`'s `extensions` pass-through was never the barrier — it is a transparent channel that already carries any variant.

**`precise_outer_wall`** — when `true`, the perimeter generator compensates outer-wall width to hit the model boundary precisely. Gated on `wall_sequence == InnerOuter` because inner walls must be committed first for the compensation math to work.

**`detect_thin_wall`** — when `true`, the perimeter generator inserts `LoopType::ThinWall` extrusion paths in regions too narrow for a full wall pair. Disable to suppress thin-wall fill in favour of gap-fill only.

**`filter_out_gap_fill`** — minimum gap width (mm) below which `LoopType::GapFill` paths are suppressed. `0.0` means emit all gap-fill. Values larger than `line_width` suppress most gap-fill paths. Emitted as `ExtrusionRole::GapFill` in G-code.

**`wall_sequence`** — controls the print order of outer and inner walls per layer. Enum variants:
- `OuterInner` — outer wall prints first; better surface quality on slow machines.
- `InnerOuter` — inner walls print first; better dimensional accuracy (default).
- `InnerOuterInner` — inner walls first, outer wall next, remaining inner walls last; balances both goals by bracketing the outer wall.

**`min_width_top_surface`** — OrcaSlicer `min_width_top_surface` (`coFloatOrPercent`, canonical default `300%` of line width). Minimum wall width applied when narrowing walls on top solid surfaces. **Packet 150:** `arachne-perimeters`'s copy is retyped `float_or_percent`, resolved module-side via `ConfigView::get_abs_value`, closing G6/D-104h for this key. **Packet 152:** `arachne-perimeters` consumes it — the `only_one_wall_top` second WallToolPaths pass filters top sub-area walls by this width.

**Packet 184 (D-152 classic half, now closed).** `classic-perimeters` no longer registers this as a fixed mm float and no longer reads-and-discards it. Both perimeter modules now agree on `type = "float_or_percent"`, `default = "0.0"`, `unit = "%"`, `min = 0.0`, and `classic-perimeters` **gates its `only_one_wall_top` split on it**: at the split call site, top sub-areas whose minimum bounding-box extent falls below the resolved threshold are retained out of the top portion (they keep the full configured wall count), and the survivors are passed through `offset2_ex` (shrink by `-t`, expand by `+t + 0.85 × perimeter_width`, the `0.85` thin-lettering constant kept verbatim from canonical `PerimeterGenerator::split_top_surfaces`) with an empty-result fallback. At the `"0.0"` default the gate is **off**, so behaviour is unchanged for existing profiles.

**Nuance — the two modules resolve the same key against different bases.** `classic-perimeters` resolves it via `get_abs_value` against `inner_wall_line_width`, matching canonical's `ratio_over`. `arachne-perimeters` resolves it against `ArachneParams::preferred_bead_width_outer` (the canonical `bead_width_0` target, derived from `outer_wall_line_width` per ADR-0043). When outer and inner wall widths are equal — the default — the two agree; when they differ, the *same percent string* resolves to a different absolute threshold in each module. Reconciling the arachne base to the inner width is not packet 184's work.

The gate deliberately does **not** port canonical's additional `ext_perimeter_spacing/2` floor on the threshold (`[FWD-2]`), matching the already-landed arachne half.

---

## Overhangs (packet 149)

Keys registered on both `classic-perimeters` and `arachne-perimeters` mirroring OrcaSlicer's overhang-wall `PrintConfig.cpp` options. Defaults and source-of-truth live in the respective module manifests under `modules/core-modules/<name>/<name>.toml`.

| Key | Type | Default | Range | Module(s) |
|---|---|---|---|---|
| `detect_overhang_wall` | bool | `true` | — | `classic-perimeters`, `arachne-perimeters` |
| `overhang_reverse` | bool | `false` | — | `classic-perimeters`, `arachne-perimeters` |
| `overhang_reverse_internal_only` | bool | `false` | — | `classic-perimeters`, `arachne-perimeters` |
| `overhang_reverse_threshold` | float_or_percent | `"50%"` | `[0.0, 20.0] mm` literal max; percent magnitudes exempt | `classic-perimeters`, `arachne-perimeters` |
| `extra_perimeters_on_overhangs` | bool | `false` | — | `classic-perimeters`, `arachne-perimeters` (re-published on `arachne-perimeters`; `classic-perimeters` has carried this key since packet 108 / T-077) |

**`detect_overhang_wall`** — when `true`, both perimeter holders run the canonical overhang-wall geometric split (`traverse_loops` / `traverse_extrusions` in `PerimeterGenerator.cpp`) on layers above the raft: each wall loop is split against the previous-layer footprint grown by `nozzle_diameter / 2`, spans inside keep the wall role/width/flow, and unsupported spans are emitted as `ExtrusionRole::OverhangPerimeter` (`;TYPE:Overhang wall`) with the canonical `overhang_flow` width/flow. The same gate also enables canonical `detect_steep_overhang`: a per-island, per-class threshold test against the region's previous-layer footprint, evaluated on eligible odd layers above the raft (`layer_index % 2 == 1 && layer_index > support_raft_layers`). When `false`, no geometric split runs and both contour and hole classes are marked steep on every island that has a wall on those eligible layers. The overhang speed/fan classification consumer remains the existing `overhang-classifier-default` finalization module (see "Overhang speed key consumption" below).

**`overhang_reverse`** / **`overhang_reverse_internal_only`** — mirror OrcaSlicer's wall-winding-reversal options (alternating print direction to reduce sagging on printed-in-air perimeters). The decision is live in both `classic-perimeters` and `arachne-perimeters`, scoped per **island** and per **class** (contour vs hole): once any wall of an island/class is steep, every closed loop of that island/class reverses. `overhang_reverse` defaults to `false` and gates the whole pass (disabled leaves emitted wall order unchanged). `overhang_reverse_internal_only` skips outer loops (`perimeter_index == 0`): always on the `detect_overhang_wall=false` arm, and on the detect arm unless the outer loop is fully unsupported (no segment lies in the lower footprint grown by `0.5 * nozzle_diameter`, matching canonical `lower_slices_polygons()` / `lower_polygons_series->back()`). `overhang_reverse_threshold` is resolved per extrusion width: `0` (below `EPSILON`) marks every class steep unconditionally; otherwise a wall is steep when a segment exits the previous-layer footprint offset by `threshold - 0.5 * width`. Arachne uses its per-path width from canonical `thick_polyline_to_multi_path` and adds the half-nozzle second arm (`erOverhangPerimeter`); classic uses the role width (`outer_wall_line_width` at `perimeter_index == 0`, `inner_wall_line_width` otherwise) with no second arm.

**`overhang_reverse_threshold`** — OrcaSlicer `coFloatOrPercent` key (`ratio_over = line_width`, default `50%`, `min = 0`, literal `max = 20` mm). Declared on both perimeter manifests; percent magnitudes (`50%`, `100%`) are exempt from the literal max while a literal `25` is rejected at resolution. Values below `EPSILON` (1e-4 mm) mean "reverse every eligible odd layer".

**`extra_perimeters_on_overhangs`** — already present on `classic-perimeters` since packet 108/T-077 (see the generated **Module-owned config keys** table above); packet 149 re-publishes it on `arachne-perimeters` for cross-generator parity. When `true`, adds extra perimeter loops specifically over overhang regions to improve their surface strength.

---

## Strength (packet 149)

Keys registered on `arachne-perimeters` for the alternating-extra-wall strength feature, plus two pre-existing gate keys re-registered here for the alternating-extra-wall gate condition.

| Key | Type | Default | Range | Module(s) |
|---|---|---|---|---|
| `alternate_extra_wall` | bool | `false` | — | `arachne-perimeters` |
| `spiral_vase` | bool | `false` | — | `arachne-perimeters` |
| `sparse_infill_density` | float | `20.0` | % | `arachne-perimeters` |

**`alternate_extra_wall`** — OrcaSlicer `alternate_extra_wall` (`coBool`, default `false`). When `true`, `arachne-perimeters` bumps `ArachneParams.max_bead_count` by `+2` on odd layers — this codebase's beading stack emits `max_bead_count / 2` walls, so a `+2` bump is the PnP-side equivalent of OrcaSlicer's `loop_number++` for this option. Gated on `!spiral_vase && sparse_infill_density > 0`, mirroring OrcaSlicer's own gate (alternating extra walls only make sense with solid infill present and outside spiral-vase mode).

**`spiral_vase`** — registered on `arachne-perimeters` solely to provide the gate condition for `alternate_extra_wall` above; no spiral-vase toolpath behavior is implemented by this packet.

**`sparse_infill_density`** — registered on `arachne-perimeters` solely to provide the gate condition for `alternate_extra_wall` above (`> 0` means solid infill exists); does not change infill density behavior on the perimeter module itself (see `gyroid-infill`/`rectilinear-infill`/`lightning-infill`'s own `sparse_infill_density` keys in the generated **Module-owned config keys** table for the actual infill-density consumers).

---

## Bridging (packet 149)

Keys registered on both `classic-perimeters` and `arachne-perimeters`, consumed by `slicer_core::flow::bridging_flow(bridge_flow_ratio, thick_bridges)` and applied to `is_bridge` vertices' `flow_factor`.

| Key | Type | Default | Range | Module(s) |
|---|---|---|---|---|
| `bridge_flow` | float | `1.0` | — | `classic-perimeters`, `arachne-perimeters` |
| `thick_bridges` | bool | `false` | — | `classic-perimeters`, `arachne-perimeters` |

**`bridge_flow`** — OrcaSlicer `bridge_flow_ratio` equivalent. Scales the per-vertex `flow_factor` applied at `is_bridge` vertices; `1.0` is a no-op.

**`thick_bridges`** — when `true`, `bridging_flow()` now computes OrcaSlicer's round cross-section flow factor `π·dmr²/(4·w·h)` (`dmr = nozzle_diameter·sqrt(bridge_flow_ratio)`), instead of the configured `bridge_flow` ratio directly. **Packet 150:** replaced the previous hardcoded `1.0` stub with this per-vertex `Flow::bridging_flow` parity formula, closing G5.

---

## Wall count, winding, and simplification tolerances (packet 151)

Six keys registered on `arachne-perimeters` closing Arachne parity gaps
G1/G2/G7/G8/G9 (packet 151).
Defaults and source-of-truth live in
`modules/core-modules/arachne-perimeters/arachne-perimeters.toml`.

| Key | Type | Default | Range / values | Description |
|---|---|---|---|---|
| `wall_loops` | int | `2` | >= 1 | User-facing per-region perimeter count; consumed as `max_bead_count = 2 × wall_loops` (Orca `WallToolPaths.cpp:525`). |
| `wall_direction` | string | `"counter_clockwise"` | `counter_clockwise`, `clockwise` | Contour (outer-surface) winding direction; holes are always wound opposite the contour. |
| `only_one_wall_first_layer` | bool | `false` | — | When `true`, forces a single wall (`max_bead_count = 2`) on layer 0 instead of `wall_loops`. |
| `overhang_reverse_threshold` | float_or_percent | `"50%"` | [0.0, 20.0] mm literal max; percent magnitudes exempt | Overhang-steepness threshold for `overhang_reverse`; resolved per extrusion width on both holders; `0` treats every overhang as steep and reverses. |
| `wall_maximum_resolution` | float | `0.05` | [0.001, 10.0] mm | Minimum wall line-segment length (mm) for Arachne wall simplification; replaces `meshfix_maximum_resolution` on the wall path. |
| `wall_maximum_deviation` | float | `0.005` | [0.0001, 1.0] mm | Allowed positional error (mm) for Arachne wall simplification; replaces `meshfix_maximum_deviation` on the wall path. |

**`wall_loops`** — OrcaSlicer's user-facing per-region perimeter count (renamed from PnP's `wall_count`, wayfinder ticket 102). `arachne-perimeters` translates it to `max_bead_count = 2 × wall_loops` (Orca `Arachne/WallToolPaths.cpp:525`) when `max_bead_count` is not explicitly set; an explicit `max_bead_count` still wins. Closes G1's sibling `wall_loops` gap and the AC-1 acceptance criterion.

**`wall_direction`** — OrcaSlicer `wall_direction` (`coEnum`, `PrintConfig.cpp`, default `CounterClockwise`). Contour (`ExteriorSurface`) loops are forced CCW or CW per this key; hole loops are always wound opposite the contour (`PerimeterGenerator.cpp`). Closes G1.

**`only_one_wall_first_layer`** — OrcaSlicer `only_one_wall_first_layer` (`coBool`, `PrintConfig.cpp:1513-1517`). On layer 0 the perimeter generator forces `loop_number = 0` — a single outer wall — regardless of `wall_loops` (`PerimeterGenerator.cpp:2137-2139`). Also registered on `classic-perimeters` (see the "Walls (packet 104)" table above). Closes G2.

**`overhang_reverse_threshold`** — OrcaSlicer `overhang_reverse_threshold` (`coFloatOrPercent`, `PerimeterGenerator.cpp`; manifest default `"50%"`, literal max `20` mm, percent magnitudes exempt from the literal max). Live on both `arachne-perimeters` and `classic-perimeters` (see "Overhangs (packet 149)" above): resolved against each extrusion width, `0` (or any value below `EPSILON`) marks every class steep on eligible odd layers above the raft, otherwise the threshold test compares the segment against the previous-layer footprint offset by `threshold - 0.5 * width`. Arachne resolves per constant-width path (`thick_polyline_to_multi_path` segment-width split/max) and adds the half-nozzle second arm; classic resolves against the role width (`outer_wall_line_width` for outer loops, `inner_wall_line_width` otherwise) with no second arm. Closes G7.

**`wall_maximum_resolution`** / **`wall_maximum_deviation`** — OrcaSlicer `wall_maximum_resolution` / `wall_maximum_deviation` (`coFloat`, `PrintConfig.cpp`, upstream defaults `0.5` mm / `0.025` mm; PnP manifest defaults state the CODE fallbacks `0.05` mm / `0.005` mm per the reconcile guard — the code-vs-upstream default divergence is logged as `D-168-ARACHNE-SIMPLIFY-FALLBACKS-TIGHTER-THAN-CANONICAL`). These REPLACE `meshfix_maximum_resolution` / `meshfix_maximum_deviation` for the Arachne wall path (Orca `WallToolPaths.cpp`); they are wired directly (no `min()`/merge) into `ArachneParams.smallest_line_segment_squared` / `allowed_error_distance_squared` as mm² (squared). The third upstream tolerance `meshfix_maximum_extrusion_area_deviation` is a distinct parameter and intentionally NOT replaced here. Closes G9.

---

## Arachne beading strategy stack (packet 111)

Keys registered on `arachne-perimeters` for the `slicer_core::beading` `BeadingStrategy` stack (`crates/slicer-core/src/beading/`, T-210..T-216). Consumed by `BeadingStrategyFactory::create_stack` (`crates/slicer-core/src/beading/factory.rs`) — wiring into `arachne-perimeters::run_perimeters` itself is still P112's T-230. All slicer-unit defaults below assume a 0.4 mm nozzle diameter (1 unit = 100 nm; see `docs/08_coordinate_system.md`) — OrcaSlicer's `PrintConfig.cpp` registers 6 of the 13 as `coPercent` (percentage of nozzle diameter) rather than fixed lengths, so the absolute defaults here are derived (`percent × 0.4 mm`), not literal upstream constants. Two of the original 13 (`outer_wall_offset`, `max_bead_count`) have no upstream `PrintConfig.cpp` entry at all — internal Arachne C++ algorithm parameters in `libslic3r/Arachne/` exposed as config keys because this codebase's module boundary requires them to be configurable. Two more internal parameters (`optimal_width`, `preferred_bead_width_outer`) were ALSO exposed that way until D-160: they shadowed the user's wall widths and made arachne output invariant to `outer_wall_line_width`/`inner_wall_line_width`. They are RETIRED (ADR-0043); the module now derives them from the wall-width keys exactly as canonical `PerimeterGenerator` derives `bead_width_0`/`bead_width_x` from the wall flows. The remaining new key, `detect_thin_wall`, is a real `PrintConfig.cpp` `coBool` option (not a `coPercent`), gating whether `WideningBeadingStrategy` is wrapped into the stack at all.

| Key | Type | Default | Units | Module |
|---|---|---|---|---|
| `min_feature_size` | percent | `25%` | % of `nozzle_diameter` | `arachne-perimeters` |
| `min_bead_width` | percent | `85%` | % of `nozzle_diameter` | `arachne-perimeters` |
| `wall_transition_filter_deviation` | float | `1000` | slicer units (0.1 mm) | `arachne-perimeters` |
| `wall_transition_length` | percent | `100%` | % of `nozzle_diameter` | `arachne-perimeters` |
| `wall_transition_angle` | float | `10.0` | degrees | `arachne-perimeters` |
| `wall_distribution_count` | int | `1` | count (bead-index radius) | `arachne-perimeters` |
| `min_length_factor` | float | `0.5` | dimensionless ratio | `arachne-perimeters` |
| `initial_layer_min_bead_width` | float | `3400` | slicer units (0.34 mm) | `arachne-perimeters` |
| `outer_wall_offset` | float | `0` | slicer units | `arachne-perimeters` |
| `max_bead_count` | int | `0` | >= 0 | `arachne-perimeters` |
| `detect_thin_wall` | bool | `false` | boolean | `arachne-perimeters` |
| `inner_wall_line_width` | float_or_percent | `0` (auto sentinel) | mm (canonical `bead_width_x` source) | `arachne-perimeters` |
| `outer_wall_line_width` | float_or_percent | `0` (auto sentinel) | mm (canonical `bead_width_0` source) | `arachne-perimeters` |

**`min_feature_size`** — OrcaSlicer `min_feature_size` (`PrintConfig.cpp` ~line 6836-6845, `coPercent` of nozzle diameter, upstream default `25%`). **Packet 150:** retyped `percent`, base `nozzle_diameter` (resolved module-side via `ConfigView::get_abs_value`), closing G6/D-104h. Below this thickness, a region is too narrow for the wrapped strategy's normal bead distribution. **Maps to `WideningBeadingStrategy`'s internal `min_input_width` field** (`crates/slicer-core/src/beading/widening.rs`) — confirmed via the OrcaSlicer tooltip ("Minimum thickness of thin features; thinner is not printed, thicker is widened to min wall width"), which matches `min_input_width`'s role as the sub-threshold-detection cutoff exactly.

**`min_bead_width`** — OrcaSlicer `min_bead_width` (`PrintConfig.cpp`, `coPercent` of nozzle diameter, upstream default `85%`). Retyped `percent`, base `nozzle_diameter` (resolved module-side via `ConfigView::get_abs_value`); the former `4000`-unit (100%) default was a parity bug. Two roles: the bead width `WideningBeadingStrategy` emits for regions below `min_feature_size` (its `min_output_width`), and the base of `WallToolPaths`' `wall_split_middle_threshold = clamp(2·min_bead_width/ext_width − 1)` and `wall_add_middle_threshold = clamp(min_bead_width/width)`, which place the bead-count transitions. At 100% the split threshold clamps to 0.99 and a 0.70 mm strip prints one open centre bead where OrcaSlicer prints a closed two-bead loop (verified against the OrcaSlicer 2.4.1 CLI).

**`wall_transition_filter_deviation`** — OrcaSlicer `wall_transition_filter_deviation` (`PrintConfig.cpp` ~line 6799-6812, `coPercent` of nozzle diameter, upstream default `25%`; corrected here from the packet's original `200`-unit suggestion). Margin extending the extrusion-width range to reduce back-and-forth transitions between wall counts; maps to `DistributedBeadingStrategy`'s internal `transition_filter_dist` field (`crates/slicer-core/src/beading/distributed.rs`) — reserved there for a later decorator step, not yet read by `compute`.

**`wall_transition_length`** — OrcaSlicer `wall_transition_length` (`PrintConfig.cpp` ~line 6788-6797, `coPercent` of nozzle diameter, upstream default `100%`). **Packet 150:** retyped `percent`, base `nozzle_diameter` (resolved module-side via `ConfigView::get_abs_value`), closing G6/D-104h. Space allotted to split/join wall segments when transitioning between wall counts; maps to `DistributedBeadingStrategy`'s `default_transition_length` field. **Packet 143** wired it live: consumed by `get_transitioning_length` (`crates/slicer-core/src/beading/distributed.rs`) in the transition-end machinery (`filter_transition_mids`/`generate_all_transition_ends`).

**`wall_transition_angle`** — OrcaSlicer `wall_transition_angle` (`PrintConfig.cpp` ~line 6814-6825, `coFloat`, degrees, upstream default `10.0` — matches the packet's original suggestion exactly). Threshold wedge angle above which no wall-count transition occurs. **Packet 144** wired it live: threaded via `BeadingFactoryParams::wall_transition_angle` into `filter_central` (`crates/slicer-core/src/skeletal_trapezoidation/centrality.rs`) as the centrality-predicate threshold (replacing a temporary π-cap workaround; see the historical centrality-threshold correction).

**`wall_distribution_count`** — OrcaSlicer `wall_distribution_count` (`PrintConfig.cpp` ~line 6827-6834, `coInt`, dimensionless count, upstream default `1` — matches the packet's original suggestion exactly). Maps directly to `DistributedBeadingStrategy`'s internal `distribution_count` field — the Gaussian decay radius (in bead-count units) used by `compute`'s surplus/deficit redistribution.

**`min_length_factor`** — dimensionless ratio (default `0.5`), the multiplier consumed by the not-yet-ported `removeSmallLines` step (roadmap T-227: drops odd, non-closed lines shorter than `min_length_factor * min_width`). The OrcaSlicer `PrintConfig.cpp` key found under this exact name registers as a `coFloat` in mm rather than a ratio, which may be a distinct UI-facing option sharing the name rather than the internal Arachne algorithm parameter T-227 targets; the ratio semantics here follow the well-documented CuraEngine/Orca Arachne source (`WallToolPaths.cpp`) that T-227 cites. **Packet 146** wired it live: consumed by `remove_small_lines` (`crates/slicer-core/src/arachne/remove_small.rs`) as the non-top/bottom-layer divisor (`min_width * min_length_factor`).

**`initial_layer_min_bead_width`** — OrcaSlicer `initial_layer_min_bead_width` (`PrintConfig.cpp` ~line 6863-6871, `coPercent` of nozzle diameter, upstream default `85%`; corrected here from the packet's original `850`-unit suggestion, which mistook the percentage for a raw slicer-unit value). Minimum wall width for the first layer. Consumed via `BeadingFactoryParams::initial_layer_min_bead_width` → `WideningBeadingStrategy` (`crates/slicer-core/src/beading/`), read module-side in `arachne-perimeters` (`arachne_params_from_config`).

**`outer_wall_offset`** — not a user-facing OrcaSlicer `PrintConfig.cpp` option; it is an internal Arachne algorithm parameter (`coord_t`) threaded through `BeadingStrategyFactory`/`OuterWallInsetBeadingStrategy`. Maps to `OuterWallInsetBeadingStrategy`'s offset amount; `0` (matches the packet's original suggestion) disables the decorator's inward offset.

**`max_bead_count`** — not a user-facing OrcaSlicer `PrintConfig.cpp` option; upstream computes it internally as `2 * inset_count` (capped) in `Arachne/WallToolPaths.cpp`. This codebase exposes it directly as a config key consumed by `LimitedBeadingStrategy`'s cap threshold. The manifest default is `0`, meaning auto-derive `2 × wall_loops`; an explicit non-zero `max_bead_count` overrides that.

**`inner_wall_line_width` / `outer_wall_line_width`** (on `arachne-perimeters`) — `float_or_percent` keys with default `0` (the auto sentinel, matching upstream `coFloatOrPercent` default `0`), mirroring the classic-perimeters keys. The module derives its two beading targets from them: `optimal_width` (struct field; canonical `bead_width_x` = `perimeter_flow.scaled_spacing()`, i.e. the INNER wall) from `inner_wall_line_width`, and `preferred_bead_width_outer` (struct field; canonical `bead_width_0` = `ext_perimeter_flow.scaled_spacing()`, i.e. the OUTER wall) from `outer_wall_line_width`, converting width → Flow spacing via `line_width_to_spacing` before feeding the strategy stack and converting back at emission (`VariableWidth.cpp::thick_polyline_to_multi_path`). The former config keys `optimal_width`/`preferred_bead_width_outer` — Arachne-internal knobs exposed as user config — are RETIRED per ADR-0043 because they shadowed the wall widths. The `ArachneParams` STRUCT fields keep the canonical names; only the config keys are gone.

**`detect_thin_wall`** — OrcaSlicer `detect_thin_wall` (`PrintConfig.cpp`, `coBool`, upstream default `false`, label "Detect thin wall", tooltip "Detect thin wall which can't contain two line width. And use single line to print."). Gates whether `WideningBeadingStrategy` is wrapped into the `BeadingStrategyFactory::create_stack` composition at all — maps to the internal Arachne `print_thin_walls` parameter passed into `BeadingStrategyFactory::makeStrategy`. `false` (the default, matching upstream exactly) means `WideningBeadingStrategy` is **absent from the stack entirely**, not merely a no-op — the same absent-vs-no-op convention already used for `OuterWallInsetBeadingStrategy`/`outer_wall_offset`.

---

## Host command execution trust boundary (`post_process`)

`post_process` executes host commands by design. `crates/slicer-runtime/src/run.rs::run_post_process_script` runs each configured entry through `cmd /C` on Windows or `$SHELL -c` elsewhere, with the `<output>.pp` working-copy path as the final argument. This is canonical `PostProcessor.cpp::run_post_process_scripts` parity, not a hardening gap.

The trust boundary is configuration the user authored: only an explicit `--config` value is honoured. DEV-206 clause (a) refuses a model-supplied `post_process` value with a warning during the override merge, so a downloaded model cannot arm arbitrary host commands.

---

## Maintenance Notes

- When adding a new config key:
  1. Choose host-registered **only if** the key is consumed by a host built-in.
     Otherwise the module manifest (`modules/core-modules/<name>/<name>.toml`
     `[config.schema]`) is the right home.
  2. For a **module-owned** key: add it to the manifest, then run
     `cargo xtask gen-config-docs` — the generated tables above update
     automatically. Do not hand-edit the generated blocks.
  3. For a **host-registered** key: add the default to the consumer struct, mirror
     it into `docs/config/host-keys.toml`, extend the lock test in
     `FeedrateConfig` in `crates/slicer-ir/src/feedrate.rs` (locked by `host_keys_doc_lock_tdd`), then run `cargo xtask gen-config-docs`.
  4. Cross-reference from the relevant packet's design doc.
- Removing a key requires a major IR / WIT bump (see
  `docs/02_ir_schemas.md` "IR Versioning Contract").
- This file is enumerated; the `docs/03_wit_and_manifest.md` "Config Field
  Types Reference" remains the source of truth for the meta-format
  (`type`, `min`, `max`, `unit`, `display`, `group`, `advanced`).
