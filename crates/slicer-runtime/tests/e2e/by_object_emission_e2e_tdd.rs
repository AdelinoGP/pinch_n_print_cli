//! Packet 58, end-to-end: a `print_sequence = "by object"` slice through the real
//! runner, resolver, core modules and emitter.
//!
//! The emitter-level partition and inter-object block are pinned by
//! `crates/slicer-gcode/tests/by_object_emission_tdd.rs`; this file proves the
//! wiring on the production path (`run_slice` → `run_slice_shared` → pipeline →
//! `DefaultGCodeEmitter`):
//!
//! - AC-5 `by_object_disables_prime_tower`: canonical
//!   `DynamicPrintConfig::normalize_fdm_2` (`src/libslic3r/PrintConfig.cpp`)
//!   clears `enable_prime_tower` for a by-object print with more than one object;
//!   the port resolves it to `false` in the default and every per-object config,
//!   so the wipe-tower module emits no tower.
//! - AC-7 `by_object_slice_emits_and_is_deterministic`: canonical
//!   `GCode::_do_export`'s by-object branch (`src/libslic3r/GCode.cpp`) exports
//!   N single-object passes, so the `;Z:` sequence restarts at the instance
//!   boundary and the export is reproducible.
//! - AC-8 `single_object_by_object_matches_by_layer`: a one-object scene takes
//!   the same emission path in both modes.
//!
//! Fixtures are two copies of `resources/20mm_cube.obj` (20 mm on a side, one
//! object per load) with the second copy's vertices translated in X, so the raw
//! edge gap is the offset minus 20 mm. The canonical clearance requirement at
//! the default `extruder_clearance_radius = 40` is 39.8 mm of edge gap, so the
//! 100 mm offset used here clears the packet-57 gate.
//!
//! Verification: `cargo test -p slicer-runtime --test e2e -- by_object`

#![allow(missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::{BoundingBox3, MeshIR, ObjectMesh, Point3};
use slicer_runtime::{run_slice, SliceRunOptions};

fn workspace_root() -> PathBuf {
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by cargo test");
    PathBuf::from(manifest_dir)
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must be resolvable")
}

fn cube_model(root: &Path) -> PathBuf {
    root.join("resources").join("20mm_cube.obj")
}

/// The 20 mm cube loaded as a one-object `MeshIR`.
fn single_cube_mesh(root: &Path) -> MeshIR {
    slicer_model_io::load_model(&cube_model(root)).expect("20mm cube must load")
}

/// World-space bounding box over raw mesh vertices, matching what
/// `slicer_model_io::load_model` records (`compute_bounding_box_union` over the
/// untransformed mesh). The fixture's transforms read as identity through the
/// host readers: `Transform3d::default()` is the identity since packet 10
/// step 3, and a legacy all-zero matrix still decodes as identity through
/// `Transform3d::is_all_zero_matrix`.
fn world_bounding_box(objects: &[ObjectMesh]) -> BoundingBox3 {
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    for object in objects {
        for vertex in &object.mesh.vertices {
            min.x = min.x.min(vertex.x);
            min.y = min.y.min(vertex.y);
            min.z = min.z.min(vertex.z);
            max.x = max.x.max(vertex.x);
            max.y = max.y.max(vertex.y);
            max.z = max.z.max(vertex.z);
        }
    }
    BoundingBox3 { min, max }
}

/// Two copies of the 20 mm cube, ids `cube#0` and `cube#1`, the second offset
/// by `second_offset_x_mm` in X. Each copy is loaded independently so the
/// fixture owns its geometry, and the second copy's cached `world_z_extent` is
/// re-derived from its translated vertices.
fn two_cube_mesh(root: &Path, second_offset_x_mm: f32) -> MeshIR {
    let model = cube_model(root);
    let mut first = slicer_model_io::load_model(&model).expect("first 20mm cube must load");
    let mut second = slicer_model_io::load_model(&model).expect("second 20mm cube must load");
    assert_eq!(first.objects.len(), 1, "the OBJ must load as one object");
    assert_eq!(second.objects.len(), 1, "the OBJ must load as one object");

    let mut first = first.objects.remove(0);
    let mut second = second.objects.remove(0);
    first.id = "cube#0".to_string();
    second.id = "cube#1".to_string();

    for vertex in &mut second.mesh.vertices {
        vertex.x += second_offset_x_mm;
    }
    second.world_z_extent = slicer_model_io::loader::object_world_z_extent(&second);

    let objects = vec![first, second];
    let build_volume = world_bounding_box(&objects);
    MeshIR {
        schema_version: slicer_ir::CURRENT_MESH_IR_SCHEMA_VERSION,
        objects,
        build_volume,
    }
}

fn slice_options(root: &Path, mesh: MeshIR, config_path: PathBuf) -> SliceRunOptions {
    SliceRunOptions {
        mesh: Arc::new(mesh),
        model_label: String::from("by_object_emission_e2e_tdd"),
        module_dirs: vec![root.join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_path: Some(config_path),
        ..Default::default()
    }
}

/// Write a JSON config file from `(key, JSON literal)` pairs, so a bool or a
/// string value travels through the real resolver exactly as authored.
fn write_config(dir: &Path, name: &str, entries: &[(&str, &str)]) -> PathBuf {
    let body = entries
        .iter()
        .map(|(key, literal)| format!("\"{key}\": {literal}"))
        .collect::<Vec<_>>()
        .join(", ");
    let path = dir.join(name);
    std::fs::write(&path, format!("{{ {body} }}")).expect("config file must be writable");
    path
}

/// Every `; <key> = <value>` line inside the G-code `CONFIG_BLOCK`, in emission
/// order.
fn config_block_values(gcode: &str, key: &str) -> Vec<String> {
    let mut inside_block = false;
    let mut values = Vec::new();
    for line in gcode.lines() {
        let line = line.trim();
        if line == "; CONFIG_BLOCK_START" {
            inside_block = true;
            continue;
        }
        if line == "; CONFIG_BLOCK_END" {
            inside_block = false;
            continue;
        }
        if !inside_block {
            continue;
        }
        let Some(pair) = line.strip_prefix("; ") else {
            continue;
        };
        if let Some(value) = pair.strip_prefix(&format!("{key} = ")) {
            values.push(value.to_string());
        }
    }
    values
}

/// `(line index, z)` for every raw `;Z:` marker, in emission order.
fn z_markers(gcode: &str) -> Vec<(usize, f32)> {
    gcode
        .lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let raw = line.trim().strip_prefix(";Z:")?;
            let z = raw.parse::<f32>().unwrap_or_else(|error| {
                panic!(";Z: marker must carry a number, got {raw:?}: {error}")
            });
            Some((index, z))
        })
        .collect()
}

/// Index of the first line containing `needle`.
fn first_line_containing(gcode: &str, needle: &str) -> Option<usize> {
    gcode.lines().position(|line| line.contains(needle))
}

// ============================================================================
// AC-5: prime tower off
// ============================================================================

/// AC-5. A by-object print with two objects clears `enable_prime_tower` in the
/// default resolved config and in every per-object config, so the wipe-tower
/// module emits no tower and the emitter's `MissingToolchangePurge` guard never
/// fires.
///
/// Canonical: `DynamicPrintConfig::normalize_fdm_2` (`src/libslic3r/PrintConfig.cpp`)
/// clears `enable_prime_tower` for `print_sequence == by object && num_objects > 1`
/// (smooth timelapse / wrapping detection, its only suppressors, do not exist in
/// this port; packet 58 § Deviations item 10 records that the port counts
/// instances where canonical counts model objects).
///
/// The fixture authors `enable_prime_tower: true` globally (the key is now
/// whole-print-only, so an object-scoped statement would be rejected), so each
/// observation below is falsifiable: the authored value says `true`, the port
/// must resolve `false` in both the default and every per-object config.
///
/// Packet 20 AC-N3: the forced-off override also takes precedence when
/// `timelapse_type = "smooth"` (which otherwise keeps the tower).
///
/// Falsified by: a `1` reaching the `CONFIG_BLOCK` (default resolved config), any
/// region-carried per-object config reading `true`, a `;TYPE:Prime tower`
/// section, or a `MissingToolchangePurge` error.
#[test]
fn by_object_disables_prime_tower() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = write_config(
        dir.path(),
        "by_object_prime_tower.json",
        &[
            ("print_sequence", "\"by object\""),
            ("enable_prime_tower", "true"),
            // Packet 20 AC-N3: the forced-off override takes precedence even
            // when smooth timelapse (which otherwise requires/keeps the tower)
            // is selected.
            ("timelapse_type", "\"smooth\""),
        ],
    );

    let mesh = two_cube_mesh(&root, 100.0);
    let authored_global = std::fs::read_to_string(&config_path)
        .expect("the config file this fixture just wrote must be readable");
    assert!(
        authored_global.contains("\"enable_prime_tower\": true"),
        "fixture invariant: the default config must author the tower ON, got {authored_global}"
    );

    let outcome = run_slice(slice_options(&root, mesh, config_path)).expect(
        "a validated two-object by-object slice must run (no MissingToolchangePurge, no \
         fail-closed rejection)",
    );
    let gcode = outcome.gcode_text.as_str();

    // (1) The default resolved config, as the serializer projects it into the
    // CONFIG_BLOCK. `ConfigOptionBool::serialize` writes `1`/`0`.
    assert_eq!(
        config_block_values(gcode, "enable_prime_tower"),
        ["0"],
        "the default resolved config must carry enable_prime_tower = false; CONFIG_BLOCK was:\n{}",
        config_block_section(gcode)
    );

    // (2) Every per-object resolved config, observed through the region map the
    // prepass committed: each region key names the object it belongs to and
    // resolves to its own interned `ResolvedConfig`, which is the value modules
    // read. Both objects must be present (a single entry would make "every
    // per-object config" vacuous), and none may carry the authored `true`.
    let region_map = outcome
        .region_map
        .as_ref()
        .expect("the by-object slice's prepass must commit a region map");
    let mut objects_with_regions: Vec<String> = Vec::new();
    for key in region_map.entries.keys() {
        if !objects_with_regions.contains(&key.object_id) {
            objects_with_regions.push(key.object_id.clone());
        }
        let config = region_map.config_for(key);
        assert!(
            !config.enable_prime_tower,
            "object {} (layer {}, region {}) must resolve enable_prime_tower = false under \
             by-object, got true",
            key.object_id, key.global_layer_index, key.region_id
        );
    }
    objects_with_regions.sort();
    assert_eq!(
        objects_with_regions,
        ["cube#0", "cube#1"],
        "both objects must contribute regions, so the per-object assertion covers both"
    );

    // (3) The consumer side: the wipe-tower module returns early on
    // `enable_prime_tower == false` (`WipeTower::process` / `WipeTower::run_finalization`'s
    // `if !self.enabled` guard in `modules/core-modules/wipe-tower/src/lib.rs`), so it
    // stages no wipe-tower entities and the emitter has nothing to print under that
    // role. The run above being `Ok` is also the absence of the emitter's
    // `MissingToolchangePurge` guard: that error is a `run_slice` failure, not
    // text inside the G-code.
    assert!(
        !gcode.contains(";TYPE:Prime tower"),
        "a by-object print (even with timelapse_type=smooth) must emit no prime-tower section; found one in:\n{}",
        section_lines(gcode, ";TYPE:Prime tower")
    );
    assert_eq!(
        config_block_values(gcode, "timelapse_type"),
        ["smooth"],
        "the fixture's smooth timelapse selection must reach CONFIG_BLOCK (forcing the host override to run)"
    );
}

fn config_block_section(gcode: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in gcode.lines() {
        if line.trim() == "; CONFIG_BLOCK_START" {
            inside = true;
        }
        if inside {
            out.push_str(line);
            out.push('\n');
        }
        if line.trim() == "; CONFIG_BLOCK_END" {
            inside = false;
        }
    }
    out
}

fn section_lines(gcode: &str, needle: &str) -> String {
    gcode
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(needle))
        .map(|(index, line)| format!("{index}: {line}"))
        .collect::<Vec<_>>()
        .join("\n")
}

// ============================================================================
// AC-7: end-to-end by-object slice
// ============================================================================

/// AC-7. Two loader-built 20 mm cubes 100 mm apart slice under
/// `print_sequence = "by object"` (no fail-closed rejection), emit object-major
/// layers — the `;Z:` sequence resets exactly once, at the second instance's
/// first layer — and a second identical run is byte-identical.
///
/// Canonical: `GCode::_do_export`'s by-object branch (`src/libslic3r/GCode.cpp`)
/// exports N independent single-object passes, so the Z sequence restarts for
/// each object rather than continuing the global layer ladder.
///
/// Falsified by: a `SliceRunError`, zero or two or more `;Z:` decreases, a
/// decrease before the `;OBJECT:cube#1` marker, markers out of `MeshIR.objects`
/// order, or any byte difference between two runs of the same input.
#[test]
fn by_object_slice_emits_and_is_deterministic() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = write_config(
        dir.path(),
        "by_object_sequence.json",
        &[("print_sequence", "\"by object\"")],
    );

    let first = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        config_path.clone(),
    ))
    .expect("a validated two-object by-object slice must reach the emitter");
    let second = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        config_path,
    ))
    .expect("the identical re-run must also succeed");

    assert!(
        !first.gcode_text.is_empty(),
        "a by-object slice must emit G-code"
    );
    assert_eq!(
        first.gcode_text, second.gcode_text,
        "a re-run of the same by-object input must be byte-identical"
    );

    // Object-major order: `;OBJECT:` markers follow `MeshIR.objects` order.
    let marker_zero = first_line_containing(&first.gcode_text, ";OBJECT:cube#0")
        .expect("the first instance must carry its ;OBJECT:cube#0 marker");
    let marker_one = first_line_containing(&first.gcode_text, ";OBJECT:cube#1")
        .expect("the second instance must carry its ;OBJECT:cube#1 marker");
    assert!(
        marker_zero < marker_one,
        "the ;OBJECT: markers must follow MeshIR.objects order (cube#0 at line {marker_zero}, \
         cube#1 at line {marker_one})"
    );

    // The second instance starts at the same layer ladder the first one did, so
    // the raw `;Z:` sequence contains exactly one decrease, and it is the first
    // `;Z:` after the second marker.
    let markers = z_markers(&first.gcode_text);
    assert!(
        markers.len() > 2,
        "the fixture must emit several layers per instance, got {markers:?}"
    );
    let decreases: Vec<usize> = markers
        .windows(2)
        .enumerate()
        .filter(|(_, pair)| pair[1].1 < pair[0].1)
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        decreases.len(),
        1,
        "the ;Z: sequence must reset exactly once, at the instance boundary; got {markers:?}"
    );
    let (reset_line, reset_z) = markers[decreases[0] + 1];
    assert!(
        reset_line > marker_one,
        "the ;Z: reset must follow the second instance's ;OBJECT: marker (reset at line \
         {reset_line}, marker at line {marker_one})"
    );
    assert!(
        reset_z < markers[decreases[0]].1,
        "the reset must lower Z (from {} to {reset_z})",
        markers[decreases[0]].1
    );
    // The second instance's ladder is the first instance's, not a continuation:
    // its first Z equals the first instance's first Z.
    assert_eq!(
        reset_z, markers[0].1,
        "the second instance must restart the layer ladder (first ;Z: {})",
        markers[0].1
    );
}

// ============================================================================
// Deviation 7: plate-level shared entities (brim / skirt) survive by-object
// ============================================================================

/// Deviation 7's e2e half (post-review, 2026-12-01), updated by packet
/// `orca-feature-gaps_06`: under `print_sequence = "by object"` the skirt is
/// still a plate-level shared entity (`"__skirt__"`) and must print once with
/// the first emitting instance, while brim entities now carry their owning
/// object's `region_key.object_id` (`modules/core-modules/skirt-brim/src/lib.rs`)
/// so each object prints its own brim in its own instance section.
///
/// Canonical: `Print::process` (`src/libslic3r/Print.cpp`) builds a skirt/brim
/// per object for by-object prints (its per-object skirt hard error assumes
/// it); the per-object skirt placement gap remains packet
/// `orca-feature-gaps_08_skirt-type-and-draft-shield-keys` / ticket 197.
///
/// Falsified by: a missing `;TYPE:Brim` or `;TYPE:Skirt` section (the review's
/// critical finding — the partition dropped both), a brim section outside an
/// object's own half, or a shared skirt after the `;OBJECT:cube#1` marker.
#[test]
fn by_object_keeps_shared_brim_and_skirt() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = write_config(
        dir.path(),
        "by_object_shared_entities.json",
        &[
            ("print_sequence", "\"by object\""),
            // Defaults are on, but authoring them makes the claim independent
            // of manifest defaults changing under the test.
            ("skirt_brim_enabled", "true"),
            ("brim_width", "8.0"),
            ("skirt_loops", "1"),
        ],
    );

    let outcome = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        config_path,
    ))
    .expect("a validated two-object by-object slice must reach the emitter");
    let gcode = outcome.gcode_text.as_str();

    let brim_lines: Vec<usize> = gcode
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(";TYPE:Brim"))
        .map(|(index, _)| index)
        .collect();
    let skirt_lines: Vec<usize> = gcode
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(";TYPE:Skirt"))
        .map(|(index, _)| index)
        .collect();
    assert!(
        !brim_lines.is_empty(),
        "the by-object stream must keep the shared brim section; ;TYPE:Brim is absent \
         (sections present: {})",
        section_lines(gcode, ";TYPE:")
    );
    assert!(
        !skirt_lines.is_empty(),
        "the by-object stream must keep the shared skirt section; ;TYPE:Skirt is absent \
         (sections present: {})",
        section_lines(gcode, ";TYPE:")
    );

    // Per-object brim: one section per instance, placed in that instance's own
    // half of the stream (the first before the second instance's marker, the
    // second after it). The skirt stays shared and prints once with the first
    // emitting instance.
    let marker_one = first_line_containing(gcode, ";OBJECT:cube#1")
        .expect("the second instance must carry its ;OBJECT:cube#1 marker");
    assert_eq!(
        brim_lines.len(),
        2,
        "each object must print its own brim; got {}",
        section_lines(gcode, ";TYPE:Brim")
    );
    assert!(
        brim_lines[0] < marker_one && brim_lines[1] > marker_one,
        "one brim section must print with each instance (marker at line {marker_one}, \
         brim sections at {brim_lines:?})"
    );
    assert_eq!(
        skirt_lines.len(),
        1,
        "the shared ;TYPE:Skirt must print exactly once; got {}",
        section_lines(gcode, ";TYPE:Skirt")
    );
    assert!(
        skirt_lines[0] < marker_one,
        "the shared ;TYPE:Skirt must print with the first instance (at line {}, before the \
         ;OBJECT:cube#1 marker at line {marker_one})",
        skirt_lines[0]
    );
}

// ============================================================================
// AC-8: single-object by-object equals by-layer
// ============================================================================

/// AC-8. One object sliced with `"by object"` and with `"by layer"` produces
/// byte-identical G-code except the `print_sequence` config line.
///
/// Port-internal mode-gating invariant (packet 58 § Deviations item 4) — the
/// installed OrcaSlicer's single-object outputs are NOT byte-identical across
/// modes (timelapse template conditionals, cooling feedrates, M73 placement;
/// carriers 199/200, ticket 201). Do not weaken this test to match Orca without
/// landing those.
///
/// Falsified by: any non-`print_sequence` line differing between the two modes,
/// a missing or duplicated `print_sequence` config line, or two identical mode
/// lines (which would make the comparison vacuous).
#[test]
fn single_object_by_object_matches_by_layer() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let by_object_config = write_config(
        dir.path(),
        "single_by_object.json",
        &[("print_sequence", "\"by object\"")],
    );
    let by_layer_config = write_config(
        dir.path(),
        "single_by_layer.json",
        &[("print_sequence", "\"by layer\"")],
    );

    let by_object = run_slice(slice_options(
        &root,
        single_cube_mesh(&root),
        by_object_config,
    ))
    .expect("a single-object by-object slice must run");
    let by_layer = run_slice(slice_options(
        &root,
        single_cube_mesh(&root),
        by_layer_config,
    ))
    .expect("the by-layer control slice must run");

    let (object_lines, object_modes) = strip_print_sequence(&by_object.gcode_text);
    let (layer_lines, layer_modes) = strip_print_sequence(&by_layer.gcode_text);
    assert_eq!(
        object_modes,
        vec!["print_sequence = by object".to_string()],
        "the by-object run must carry exactly one `print_sequence = by object` line"
    );
    assert_eq!(
        layer_modes,
        vec!["print_sequence = by layer".to_string()],
        "the by-layer run must carry exactly one `print_sequence = by layer` line"
    );

    assert_eq!(
        object_lines.len(),
        layer_lines.len(),
        "the two modes must emit the same number of lines ({} vs {})",
        object_lines.len(),
        layer_lines.len()
    );
    for (index, (object_line, layer_line)) in object_lines.iter().zip(&layer_lines).enumerate() {
        assert_eq!(
            object_line, layer_line,
            "single-object output must not depend on print_sequence: line {index} differs \
             (`by object`: {object_line:?}, `by layer`: {layer_line:?})"
        );
    }
}

/// Split G-code into its lines without the `print_sequence` config line, plus
/// the stripped `print_sequence` lines themselves (so the caller can assert
/// exactly one and that it carries the mode).
fn strip_print_sequence(gcode: &str) -> (Vec<String>, Vec<String>) {
    let mut kept = Vec::new();
    let mut modes = Vec::new();
    for line in gcode.lines() {
        match line.trim().strip_prefix("; ") {
            Some(pair) if pair.starts_with("print_sequence = ") => {
                modes.push(pair.to_string());
            }
            _ => kept.push(line.to_string()),
        }
    }
    (kept, modes)
}

// ============================================================================
// AC-9: the inter-object block completes on the production path
// ============================================================================

/// The `Z` of a `G0 Z<z> ...` / `G1 Z<z> ...` line whose only axis word is
/// `Z`. The transition block's lift carries the `Custom("Travel")` role, so the
/// serializer writes it as `G0`.
fn z_only_move(line: &str) -> Option<f32> {
    let line = line.trim();
    let rest = line
        .strip_prefix("G0 Z")
        .or_else(|| line.strip_prefix("G1 Z"))?;
    let token = rest.split_whitespace().next()?;
    token.parse::<f32>().ok()
}

/// AC-9. On the production path (`run_slice` → the WASM `machine-gcode-emit`
/// guest → `DefaultGCodeEmitter` → serializer), the two-cube by-object slice
/// completes the inter-object block that AC-2/AC-4/AC-6/AC-7 pin at unit
/// level: a nozzle line and the configured `printing_by_object_gcode` splice
/// after the boundary retract/lift/travel and immediately before the incoming
/// `;OBJECT:cube#1` marker.
///
/// Canonical: `GCode::_do_export`'s `finished_objects > 0` branch
/// (`src/libslic3r/GCode.cpp`) runs `_print_first_layer_bed_temperature`,
/// `_print_first_layer_extruder_temperatures` and `printing_by_object_gcode`
/// after the travel to the incoming object, and `GCodeWriter::set_temperature`
/// spells a single-extruder nozzle command without a tool word.
///
/// The expected lift is derived from the emitted `;Z:` ladder (max `;Z:` before
/// the marker plus `z_hop`), never from a constant, so a change to the layer
/// ladder cannot make the assertion vacuous.
///
/// Falsified by: a missing/duplicated `M117 obj 1`, a different preceding line,
/// an `M140` anywhere, a lift that is not `max ;Z: + z_hop`, a boundary retract
/// without `F1800`, or an `M117 obj` line in the by-layer control.
#[test]
fn by_object_transition_completes_the_block() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let by_object_config = write_config(
        dir.path(),
        "by_object_transition.json",
        &[
            ("print_sequence", "\"by object\""),
            (
                "printing_by_object_gcode",
                "\"M117 obj [current_object_idx]\"",
            ),
            ("z_hop", "0.8"),
        ],
    );
    let by_layer_config = write_config(
        dir.path(),
        "by_layer_transition_control.json",
        &[
            ("print_sequence", "\"by layer\""),
            (
                "printing_by_object_gcode",
                "\"M117 obj [current_object_idx]\"",
            ),
            ("z_hop", "0.8"),
        ],
    );

    let by_object = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        by_object_config,
    ))
    .expect("a validated two-object by-object slice must reach the emitter");
    let gcode = by_object.gcode_text.as_str();
    let lines: Vec<&str> = gcode.lines().collect();
    let marker = first_line_containing(gcode, ";OBJECT:cube#1")
        .expect("the second instance must carry its ;OBJECT:cube#1 marker");

    // (1) Exactly one `M117 obj 1`, before the incoming marker.
    let m117_lines: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim() == "M117 obj 1")
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        m117_lines.len(),
        1,
        "the by-object transition must render `printing_by_object_gcode` exactly once with \
         current_object_idx = 1; got {:?} in:\n{}",
        m117_lines,
        section_lines(gcode, "M117")
    );
    let m117 = m117_lines[0];
    assert!(
        m117 >= 4,
        "the by-object splice must have a retract, lift and travel before it; got index \
         {m117}; context:\n{}",
        window(&lines, m117, 4)
    );
    assert!(
        m117 < marker,
        "`M117 obj 1` must splice before the incoming ;OBJECT:cube#1 marker ({m117} vs {marker})"
    );

    // (2) The line directly before it is the single-extruder nozzle line.
    assert_eq!(
        lines[m117 - 1].trim(),
        "M104 S200 ; set nozzle temperature",
        "the nozzle line must directly precede `M117 obj 1`; context:\n{}",
        window(&lines, m117, 4)
    );

    // The boundary travel precedes the splice, and the Z-only lift precedes it.
    let travel = m117 - 2;
    assert!(
        lines[travel].starts_with("G0 X110 Y10"),
        "the boundary XY travel to the two-cube bbox centre (110, 10) must directly precede the \
         splice; context:\n{}",
        window(&lines, m117, 4)
    );
    let lift = travel - 1;
    let lift_z = z_only_move(lines[lift]).unwrap_or_else(|| {
        panic!(
            "the boundary lift must be a Z-only travel move (`G0 Z` / `G1 Z`); got {:?}; \
             context:\n{}",
            lines[lift],
            window(&lines, m117, 4)
        )
    });
    // (4) The lift is the running max layer Z plus `z_hop` (0.8 here).
    let max_z_before_marker = z_markers(gcode)
        .into_iter()
        .filter(|(index, _)| *index < marker)
        .map(|(_, z)| z)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        (lift_z - (max_z_before_marker + 0.8)).abs() <= 1e-3,
        "the boundary lift must be max ;Z: before the marker ({max_z_before_marker}) + z_hop 0.8, \
         got {lift_z}; context:\n{}",
        window(&lines, m117, 4)
    );

    // (5) The boundary retract is the fallback `F1800` retract.
    let retract = lift - 1;
    assert!(
        lines[retract].starts_with("G1 E-"),
        "the boundary retract must directly precede the lift; got {:?}; context:\n{}",
        lines[retract],
        window(&lines, m117, 4)
    );
    assert!(
        lines[retract].ends_with(" F1800"),
        "the boundary retract must carry F1800; got {:?}",
        lines[retract]
    );
    let retract_length = lines[retract]
        .trim()
        .strip_prefix("G1 E-")
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|token| token.parse::<f32>().ok())
        .unwrap_or_else(|| {
            panic!(
                "boundary retract must carry an E delta: {:?}",
                lines[retract]
            )
        });
    assert!(
        (retract_length - 0.8).abs() <= 1e-5,
        "the boundary retract must use canonical's 0.8 mm fallback (no retraction_length key is \
         authored); got {retract_length}"
    );

    // (3) The non-Klipper start sync seeds the bed writer state with the same
    // value, so the boundary bed is de-duped and no `M140` may appear anywhere.
    // The module does not parse the start template.
    let m140: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.trim_start().starts_with("M140"))
        .map(|(index, _)| index)
        .collect();
    assert!(
        m140.is_empty(),
        "the non-Klipper start sync seeds the bed state and the boundary bed is de-duped, so no \
         M140 may appear; found at {:?}",
        m140
    );

    // (6) The by-layer control: same scene and config, no by-object splice. The
    // absence of `;OBJECT:` markers keeps the template structurally unreachable.
    let by_layer = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        by_layer_config,
    ))
    .expect("the by-layer control slice must run");
    assert!(
        !by_layer.gcode_text.contains(";OBJECT:"),
        "the by-layer control must carry no ;OBJECT: markers, so the by-object splice is \
         structurally unreachable; found:\n{}",
        section_lines(&by_layer.gcode_text, ";OBJECT:")
    );
    assert!(
        !by_layer
            .gcode_text
            .lines()
            .any(|line| line.trim_start().starts_with("M117 obj")),
        "the by-layer control must emit no by-object template; found:\n{}",
        section_lines(&by_layer.gcode_text, "M117 obj")
    );
}

/// The `line` context around `index`, for assertion messages.
fn window(lines: &[&str], index: usize, radius: usize) -> String {
    let start = index.saturating_sub(radius);
    let end = (index + radius + 1).min(lines.len());
    (start..end)
        .map(|i| format!("{i}: {}", lines[i]))
        .collect::<Vec<_>>()
        .join("\n")
}
