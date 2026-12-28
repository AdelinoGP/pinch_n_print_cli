//! ADR-0075 run-path coverage for the two acceptance criteria that had none:
//! AC-5's runtime half and AC-6 end to end.
//!
//! - **AC-5 (runtime half).** `run_slice_shared` prices each tool's extruded
//!   volume with *that tool's* `filament_density` (falling back to the
//!   print-wide scalar) and omits `gcode_weight_grams` entirely when no density
//!   is configured. Before this file the weight derivation had no test on the
//!   real path: `progress_events_tdd.rs` built `SliceStatsInputs` by hand.
//! - **AC-6 (end to end).** An unpainted object that authors `extruder = 1`
//!   must resolve tool 1's config *and* be dispatched as tool 1. The region
//!   map's interned config and `slicer_wasm_host::dispatch::resolve_region_tool_index`
//!   are read for the same region, so a config/dispatch disagreement (the
//!   failure mode ADR-0075 §6 exists to remove) fails here.
//!
//! Every test drives `run_slice_with_collector` — the entry point `pnp_cli`
//! uses — over the workspace `modules/core-modules` root, so typed ingestion,
//! `merge_model_scopes`, `resolve_runtime_scopes`, the region-map producer and
//! the emitter all run. The fixtures are built in code rather than loaded from
//! an STL so the authored `extruder`/paint data is exact.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slicer_ir::{
    BoundingBox3, ConfigValue, FacetPaintData, IndexedTriangleSet, MeshIR, ObjectConfig,
    ObjectMesh, PaintLayer, PaintSemantic, PaintValue, Point3, RegionKey, Transform3d,
};
use slicer_runtime::progress_events::{
    ProgressEvent, ProgressEventType, ProgressPhase, ProgressStatus, SliceEventCollector,
};
use slicer_runtime::run::{run_slice_with_collector, SliceRunOptions};
use slicer_runtime::SliceOutcome;

const PAINTED_OBJECT: &str = "painted-tool-one";
const EXTRUDER_OBJECT: &str = "unpainted-extruder-one";

/// Per-tool densities the fixtures author: Orca `coFloats` order, element 0
/// global (tool 0 inherits it), element 1 the `Tool(1)` delta.
const TOOL_ZERO_DENSITY: f64 = 1.24;
const TOOL_ONE_DENSITY: f64 = 1.27;

/// The hand-written density oracle for a tool index, independent of every
/// production lookup (`tool_configs[t].filament_density` / `filament_density`).
fn density_of(tool: u32) -> f64 {
    match tool {
        0 => TOOL_ZERO_DENSITY,
        1 => TOOL_ONE_DENSITY,
        other => panic!("the fixture authors densities for tools 0 and 1 only, got {other}"),
    }
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn identity_transform() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

/// Axis-aligned cube `[origin, origin + extent]` in millimetres.
fn cube(origin: f32, extent: f32) -> IndexedTriangleSet {
    let lo = origin;
    let hi = origin + extent;
    let point = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    IndexedTriangleSet {
        vertices: vec![
            point(lo, lo, lo),
            point(hi, lo, lo),
            point(hi, hi, lo),
            point(lo, hi, lo),
            point(lo, lo, hi),
            point(hi, lo, hi),
            point(hi, hi, hi),
            point(lo, hi, hi),
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

fn build_volume() -> BoundingBox3 {
    BoundingBox3 {
        min: Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        max: Point3 {
            x: 200.0,
            y: 200.0,
            z: 200.0,
        },
    }
}

fn object(id: &str, mesh: IndexedTriangleSet, origin: f32, extent: f32) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh,
        transform: identity_transform(),
        // Seed the planner-visible world height, exactly as the loader does.
        world_z_extent: Some((origin, origin + extent)),
        ..Default::default()
    }
}

/// Every facet of `mesh` painted `material` tool 1.
fn paint_all_facets_tool_one(mesh: &mut ObjectMesh) {
    let facet_count = mesh.mesh.indices.len() / 3;
    mesh.paint_data = Some(FacetPaintData {
        layers: vec![PaintLayer {
            semantic: PaintSemantic::Material,
            facet_values: vec![Some(PaintValue::ToolIndex(1)); facet_count],
            strokes: vec![],
        }],
    });
}

/// One unpainted tool-0 object plus one fully painted tool-1 object, so both
/// tools extrude in a single slice.
fn painted_two_tool_mesh() -> Arc<MeshIR> {
    let mut painted = object(PAINTED_OBJECT, cube(20.0, 10.0), 20.0, 10.0);
    paint_all_facets_tool_one(&mut painted);
    Arc::new(MeshIR {
        objects: vec![
            object("unpainted-tool-zero", cube(0.0, 10.0), 0.0, 10.0),
            painted,
        ],
        build_volume: build_volume(),
        ..Default::default()
    })
}

/// One unpainted object whose config data authors `extruder = 1` (0-based tool
/// index, the spelling `ObjectMesh.config.data` carries).
fn unpainted_extruder_one_mesh() -> Arc<MeshIR> {
    let mut only = object(EXTRUDER_OBJECT, cube(0.0, 10.0), 0.0, 10.0);
    only.config = ObjectConfig {
        data: HashMap::from([("extruder".to_string(), ConfigValue::Int(1))]),
    };
    Arc::new(MeshIR {
        objects: vec![only],
        build_volume: build_volume(),
        ..Default::default()
    })
}

fn slice(
    mesh: Arc<MeshIR>,
    overrides: HashMap<String, ConfigValue>,
) -> (SliceOutcome, Vec<ProgressEvent>) {
    let collector = Arc::new(Mutex::new(SliceEventCollector::new()));
    let outcome = run_slice_with_collector(
        SliceRunOptions {
            mesh,
            model_label: "two-tier-tool-identity-fixture".to_string(),
            module_dirs: vec![core_modules_dir()],
            no_default_module_paths: true,
            config_overrides: overrides,
            ..SliceRunOptions::default()
        },
        Some(Arc::clone(&collector)),
    )
    .expect("the real slice path must accept this fixture");
    let events = collector
        .lock()
        .expect("progress collector must not be poisoned")
        .events()
        .to_vec();
    (outcome, events)
}

fn base_source() -> HashMap<String, ConfigValue> {
    HashMap::from([
        (
            "wall_generator".to_string(),
            ConfigValue::String("classic".to_string()),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
    ])
}

fn slice_stats(events: &[ProgressEvent]) -> &ProgressEvent {
    let mut found = events
        .iter()
        .filter(|event| event.event == ProgressEventType::SliceStats);
    let stats = found
        .next()
        .unwrap_or_else(|| panic!("slice_stats must be emitted; events: {:?}", names(events)));
    assert!(
        found.next().is_none(),
        "slice_stats is emitted exactly once (docs/09 §Required Events)"
    );
    stats
}

fn names(events: &[ProgressEvent]) -> Vec<ProgressEventType> {
    events.iter().map(|event| event.event).collect()
}

/// Per-tool `filament used [cm3]` values from the emitted stats block, in the
/// order the block prints them (ascending tool index of the tools that
/// extruded — `PrintEstimate::extruded_volume_mm3` is a `BTreeMap` keyed by
/// tool and holds no entry for a tool that never extruded).
fn filament_used_cm3(gcode: &str) -> Option<Vec<f64>> {
    let prefix = "; filament used [cm3] = ";
    gcode.lines().find_map(|line| {
        line.trim().strip_prefix(prefix).map(|rest| {
            rest.split(',')
                .map(|value| {
                    value
                        .trim()
                        .parse::<f64>()
                        .unwrap_or_else(|error| panic!("unparsable cm3 value {value:?}: {error}"))
                })
                .collect()
        })
    })
}

/// AC-5 runtime half: each tool's extruded volume is priced with its own
/// authored `filament_density`.
///
/// Oracle: the grams are recomputed from the per-tool volumes and the two
/// literals this fixture authors (`1.24` for tool 0, `1.27` for tool 1). The
/// volume map is the event's own `extruded_volume_mm3` (input data — the text
/// of the emitted `; filament used [cm3]` line is cross-checked against it), so
/// nothing here calls the production density helper. Replacing the per-tool
/// lookup with the print-wide scalar prices tool 1 at `1.24` and moves the
/// result by `(1.27 - 1.24) x` tool 1's volume in cm³, far outside the 1e-9
/// tolerance.
#[test]
fn per_tool_filament_density_prices_the_run_weight_statistic() {
    let mut source = base_source();
    source.insert(
        "filament_density".to_string(),
        ConfigValue::List(vec![
            ConfigValue::String(format!("{TOOL_ZERO_DENSITY}")),
            ConfigValue::String(format!("{TOOL_ONE_DENSITY}")),
        ]),
    );

    let (outcome, events) = slice(painted_two_tool_mesh(), source);
    let stats = slice_stats(&events);
    let volumes = stats
        .extruded_volume_mm3
        .as_ref()
        .unwrap_or_else(|| panic!("slice_stats must carry extruded_volume_mm3"));

    // Both tools must actually extrude, otherwise the per-tool selection is
    // unobservable and the assertion below would pass for the wrong reason.
    let tools: Vec<u32> = volumes.keys().copied().collect();
    assert_eq!(
        tools,
        vec![0, 1],
        "the fixture must extrude on both tools; observed volumes: {volumes:?}"
    );
    let volume_cm3 = |tool: u32| volumes[&tool] / 1000.0;
    assert!(
        volume_cm3(0) > 0.1 && volume_cm3(1) > 0.1,
        "both tools must extrude a non-trivial volume: {volumes:?}"
    );

    let weight = stats.gcode_weight_grams.unwrap_or_else(|| {
        panic!(
            "an authored filament_density must produce a weight; events: {:?}",
            names(&events)
        )
    });
    let expected = volume_cm3(0) * density_of(0) + volume_cm3(1) * density_of(1);
    assert!(
        (weight - expected).abs() < 1e-9,
        "weight must be sum(per-tool cm3 x that tool's density): expected {expected} g \
         ({:?} cm3 x {TOOL_ZERO_DENSITY} + {:?} cm3 x {TOOL_ONE_DENSITY}), got {weight} g",
        volume_cm3(0),
        volume_cm3(1)
    );

    // Cross-check the volume source against the emitted stats block, and price
    // it the same way. The block prints two decimals, so the allowed drift is
    // half a hundredth of a cm3 per tool times its density.
    let header = filament_used_cm3(&outcome.gcode_text).unwrap_or_else(|| {
        panic!(
            "the stats block must carry `; filament used [cm3]`; gcode:\n{}",
            outcome.gcode_text
        )
    });
    assert_eq!(
        header.len(),
        tools.len(),
        "the emitted cm3 line must carry one entry per extruding tool; got {header:?}"
    );
    let expected_from_header = header[0] * density_of(0) + header[1] * density_of(1);
    assert!(
        (weight - expected_from_header).abs() < 0.02,
        "weight {weight} g disagrees with the emitted per-tool volumes priced by the same \
         literals: {header:?} cm3 x ({TOOL_ZERO_DENSITY}, {TOOL_ONE_DENSITY}) = \
         {expected_from_header} g"
    );

    // The g-code's own grams line must agree too: it is the same rule on the
    // emitter side (`m73::filament_stats_comment_block`), so a divergence
    // between the event statistic and the printed header shows up here.
    let grams_line = outcome
        .gcode_text
        .lines()
        .find(|line| line.trim().starts_with("; filament used [g] = "))
        .unwrap_or_else(|| panic!("an authored filament_density must emit `; filament used [g]`"));
    let printed: Vec<f64> = grams_line
        .trim()
        .trim_start_matches("; filament used [g] = ")
        .split(',')
        .map(|value| value.trim().parse::<f64>().expect("parsable grams value"))
        .collect();
    assert_eq!(
        printed.len(),
        tools.len(),
        "the grams line must print one entry per extruding tool: {grams_line}"
    );
    for (position, tool) in tools.iter().enumerate() {
        let expected_grams = volume_cm3(*tool) * density_of(*tool);
        assert!(
            (printed[position] - expected_grams).abs() <= 0.005,
            "the grams line must price tool {tool} at {:?} cm3 x {} = {expected_grams} g, \
             got {} (line: {grams_line})",
            volume_cm3(*tool),
            density_of(*tool),
            printed[position]
        );
    }
}

/// AC-5 runtime half, negative: no `filament_density` anywhere means no weight
/// at all — never `0`, never a fabricated default density.
#[test]
fn unconfigured_filament_density_omits_the_run_weight_statistic() {
    let (outcome, events) = slice(painted_two_tool_mesh(), base_source());
    let stats = slice_stats(&events);

    assert!(
        stats.gcode_weight_grams.is_none(),
        "an unauthored filament_density must leave gcode_weight_grams absent, got {:?}",
        stats.gcode_weight_grams
    );
    assert!(
        !outcome.gcode_text.contains("; filament used [g]"),
        "the emitter must omit the grams line when no density is configured"
    );
}

/// AC-6 end to end: an unpainted object that authors `extruder = 1` resolves
/// tool 1's config **and** dispatches as tool 1.
///
/// The two halves are read from the same `RegionMapIR`: the interned config is
/// what the region prints with (its `line_width` must be `tool_config:1`'s
/// `0.65`, not the print-wide `0.45`), and `dispatch::resolve_region_tool_index`
/// is what every consumer of the region's physical tool answers. If the
/// authored `extruder` never reaches `ResolvedConfig.extensions["extruder"]`
/// the config half still says tool 1 while the dispatch half says tool 0 — the
/// exact disagreement ADR-0075 §6 claims this packet removes.
#[test]
fn unpainted_object_extruder_selects_tool_one_config_and_needs_no_dispatch_fallback() {
    let mut source = base_source();
    source.insert(
        "tool_config:1:line_width".to_string(),
        ConfigValue::Float(0.65),
    );

    let (outcome, _events) = slice(unpainted_extruder_one_mesh(), source);
    let region_map = outcome
        .region_map
        .clone()
        .expect("the prepass must commit a RegionMapIR for this fixture");

    let key = RegionKey {
        global_layer_index: 0,
        object_id: EXTRUDER_OBJECT.to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    assert!(
        region_map.entries.contains_key(&key),
        "the unpainted object's base region must be interned; keys: {:?}",
        region_map.entries.keys().collect::<Vec<_>>()
    );

    let config = region_map.config_for(&key);
    assert!(
        (config.line_width - 0.65).abs() < 1e-6,
        "an object authoring extruder = 1 must resolve tool_config:1's line_width 0.65, got {}",
        config.line_width
    );
    assert_eq!(
        config.extensions.get("extruder"),
        Some(&ConfigValue::Int(1)),
        "the region's resolved config must carry the authored extruder as an extension; \
         observed extensions: {:?}",
        config.extensions
    );

    // The dispatch layer's own answer for this exact region.
    let dispatched = slicer_wasm_host::dispatch::resolve_region_tool_index(
        &[],
        Some(&region_map),
        key.global_layer_index,
        &key.object_id,
        key.region_id,
    );
    assert_eq!(
        dispatched,
        1,
        "dispatch must send this region to tool 1, matching its config (config extensions \
         extruder: {:?})",
        config.extensions.get("extruder")
    );

    // …and the geometry really is emitted on tool 1.
    assert!(
        outcome.gcode_text.lines().any(|line| line.trim() == "T1"),
        "the sliced g-code must select tool 1 for the object that authors extruder = 1; \
         tool-change lines: {:?}",
        outcome
            .gcode_text
            .lines()
            .filter(|line| line.trim().starts_with('T') && line.len() <= 4)
            .collect::<Vec<_>>()
    );
}

// ── Packet 68: extruder_offset + physical_extruder_map end-to-end ──────────

fn config_block_value(gcode: &str, key: &str) -> Option<String> {
    let start = gcode.find("; CONFIG_BLOCK_START")?;
    let end = gcode[start..].find("; CONFIG_BLOCK_END")? + start;
    let prefix = format!("; {key} = ");
    gcode[start..end]
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()).map(str::to_owned))
}

fn exact_tool_lines(gcode: &str) -> Vec<String> {
    gcode
        .lines()
        .map(str::trim)
        .filter(|line| {
            line.strip_prefix('T')
                .is_some_and(|rest| !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()))
        })
        .map(str::to_owned)
        .collect()
}

fn filament_used_mm_line(gcode: &str) -> String {
    gcode
        .lines()
        .find(|line| line.trim_start().starts_with("; filament used [mm] = "))
        .unwrap_or_else(|| {
            panic!(
                "gcode must carry `; filament used [mm]`; gcode tail:\n{}",
                &gcode[gcode.len().saturating_sub(1200)..]
            )
        })
        .trim()
        .to_string()
}

#[derive(Clone, Debug, PartialEq)]
struct ExtrusionSample {
    /// Physical tool active when the line was emitted (`T0` / `T1`).
    physical_tool: String,
    /// Active `;TYPE:` section label (`Outer wall`, `Skirt`, ...).
    section: String,
    x: f32,
    y: f32,
    e: f32,
}

/// Every `G1 X.. Y.. E..` extrusion line in stream order, tagged with the
/// active physical `T<n>` wire tool and the active `;TYPE:` section.
fn extrusion_samples(gcode: &str) -> Vec<ExtrusionSample> {
    let mut tool = String::new();
    let mut section = String::new();
    let mut out = Vec::new();
    for raw in gcode.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix(";TYPE:") {
            section = rest.trim().to_string();
            continue;
        }
        if let Some(rest) = line.strip_prefix('T') {
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                tool = line.to_string();
                continue;
            }
        }
        if !line.starts_with("G1 ")
            || !line.contains(" X")
            || !line.contains(" Y")
            || !line.contains(" E")
        {
            continue;
        }
        let token = |prefix: char| -> Option<f32> {
            line.split_whitespace()
                .find_map(|part| part.strip_prefix(prefix))
                .and_then(|value| value.parse::<f32>().ok())
        };
        if let (Some(x), Some(y), Some(e)) = (token('X'), token('Y'), token('E')) {
            out.push(ExtrusionSample {
                physical_tool: tool.clone(),
                section: section.clone(),
                x,
                y,
                e,
            });
        }
    }
    out
}

/// One unpainted single-tool cube, so the slice emits only tool 0.
fn single_cube_mesh() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects: vec![object("single-cube", cube(0.0, 10.0), 0.0, 10.0)],
        build_volume: build_volume(),
        ..Default::default()
    })
}

/// Two sequential instances with the tool-1 object first and enough spacing
/// for the sequential clearance gate, so the physical tool sequence emits a
/// `ToolChange` to both logical tools (`T1` / `T0` under map `[1, 0]`).
fn painted_tool_one_first_sequential_mesh() -> Arc<MeshIR> {
    let mut painted = object(PAINTED_OBJECT, cube(20.0, 10.0), 20.0, 10.0);
    paint_all_facets_tool_one(&mut painted);
    Arc::new(MeshIR {
        objects: vec![
            painted,
            object("unpainted-tool-zero", cube(120.0, 10.0), 120.0, 10.0),
        ],
        build_volume: build_volume(),
        ..Default::default()
    })
}

/// AC-7 (packet 68): a two-extruder slice emits matching `CONFIG_BLOCK`
/// geometry/tool-map rows, shifts tool-1 XY by `(-12, +3)` with unchanged
/// filament usage, and swaps physical `T1`/`T0`; a default single-extruder
/// slice shifts nothing, keeps its `T` commands, and omits
/// `physical_extruder_map`.
#[test]
fn extruder_offset_and_physical_map_end_to_end() {
    let mut two_extruder = base_source();
    two_extruder.extend([
        (
            "print_sequence".to_string(),
            ConfigValue::String("by object".to_string()),
        ),
        (
            "nozzle_diameter".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("0.4".to_string()),
                ConfigValue::String("0.6".to_string()),
            ]),
        ),
        (
            "filament_map".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("1".to_string()),
                ConfigValue::String("2".to_string()),
            ]),
        ),
        (
            "physical_extruder_map".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("1".to_string()),
                ConfigValue::String("0".to_string()),
            ]),
        ),
    ]);

    let mut offset_run = two_extruder.clone();
    offset_run.insert(
        "extruder_offset".to_string(),
        ConfigValue::List(vec![
            ConfigValue::String("0x0".to_string()),
            ConfigValue::String("12x-3".to_string()),
        ]),
    );
    let mut control_run = two_extruder;
    control_run.insert(
        "extruder_offset".to_string(),
        ConfigValue::List(vec![
            ConfigValue::String("0x0".to_string()),
            ConfigValue::String("0x0".to_string()),
        ]),
    );

    let sequential_mesh = painted_tool_one_first_sequential_mesh();
    let (offset, _) = slice(Arc::clone(&sequential_mesh), offset_run);
    let (control, _) = slice(sequential_mesh, control_run);

    assert_eq!(
        config_block_value(&offset.gcode_text, "extruder_offset").as_deref(),
        Some("0x0,12x-3"),
        "CONFIG_BLOCK must reconstruct the canonical coPoints list"
    );
    assert_eq!(
        config_block_value(&offset.gcode_text, "physical_extruder_map").as_deref(),
        Some("1,0"),
        "CONFIG_BLOCK must emit the authored int-list"
    );
    assert_eq!(
        filament_used_mm_line(&offset.gcode_text),
        filament_used_mm_line(&control.gcode_text),
        "extruder_offset must not change filament usage"
    );

    let offset_samples = extrusion_samples(&offset.gcode_text);
    let control_samples = extrusion_samples(&control.gcode_text);
    assert_eq!(
        offset_samples.len(),
        control_samples.len(),
        "shifted extrusion moves keep the same count as the zero-offset control"
    );
    assert!(
        control_samples.iter().any(|s| s.physical_tool == "T1")
            && control_samples.iter().any(|s| s.physical_tool == "T0"),
        "the fixture must extrude on both physical tools; tool lines: {:?}",
        exact_tool_lines(&control.gcode_text)
    );
    let mut shifted_tool_one = 0usize;
    for (offset_sample, control_sample) in offset_samples.iter().zip(&control_samples) {
        assert_eq!(
            offset_sample.physical_tool, control_sample.physical_tool,
            "physical T mapping must match the control run"
        );
        assert!(
            (offset_sample.e - control_sample.e).abs() < 1e-4,
            "E delta must be invariant at ({}, {}): offset {} vs control {}",
            control_sample.x,
            control_sample.y,
            offset_sample.e,
            control_sample.e
        );
        let (expected_x, expected_y) = if control_sample.physical_tool == "T0" {
            // Physical T0 is logical tool 1 / extruder 1, offset 12x-3.
            shifted_tool_one += 1;
            (control_sample.x - 12.0, control_sample.y + 3.0)
        } else {
            (control_sample.x, control_sample.y)
        };
        assert!(
            (offset_sample.x - expected_x).abs() < 1e-3
                && (offset_sample.y - expected_y).abs() < 1e-3,
            "tool-1 XY must shift by (-12, +3), tool-0 unchanged under {:?}: offset ({}, {}) vs control ({}, {})",
            control_sample.physical_tool,
            offset_sample.x,
            offset_sample.y,
            control_sample.x,
            control_sample.y
        );
    }
    assert!(
        shifted_tool_one > 0,
        "the offset check must observe tool-1 extrusions"
    );

    let offset_tools = exact_tool_lines(&offset.gcode_text);
    let control_tools = exact_tool_lines(&control.gcode_text);
    assert_eq!(
        offset_tools, control_tools,
        "physical tool selection must be driven only by physical_extruder_map"
    );
    assert!(
        offset_tools.iter().any(|line| line == "T1")
            && offset_tools.iter().any(|line| line == "T0"),
        "physical_extruder_map [1, 0] must emit swapped T1/T0; got {offset_tools:?}"
    );

    // Default single-extruder slice: no map authored, default offset 0x0.
    let (single, _) = slice(single_cube_mesh(), base_source());
    assert_eq!(
        config_block_value(&single.gcode_text, "physical_extruder_map"),
        None,
        "an unauthored physical_extruder_map must be omitted from CONFIG_BLOCK"
    );
    assert_eq!(
        config_block_value(&single.gcode_text, "extruder_offset").as_deref(),
        Some("0x0"),
        "the default extruder_offset renders as its canonical 0x0 scalar"
    );
    let single_tools = exact_tool_lines(&single.gcode_text);
    assert!(
        single_tools.iter().all(|line| line == "T0"),
        "default single-extruder T commands must stay unchanged (T0 only); got {single_tools:?}"
    );
    let single_samples = extrusion_samples(&single.gcode_text);
    let single_object_samples: Vec<&ExtrusionSample> = single_samples
        .iter()
        .filter(|sample| !matches!(sample.section.as_str(), "Skirt" | "Brim"))
        .collect();
    assert!(
        !single_object_samples.is_empty(),
        "the single-extruder fixture must extrude object geometry; sections: {:?}",
        single_samples
            .iter()
            .map(|sample| sample.section.as_str())
            .collect::<std::collections::BTreeSet<_>>()
    );
    for sample in single_object_samples {
        assert!(
            sample.x >= -1.0
                && sample.x <= 11.0
                && sample.y >= -1.0
                && sample.y <= 11.0,
            "default single-extruder object coordinates must stay unshifted within the 10 mm cube: x={} y={} tool={} section={}",
            sample.x,
            sample.y,
            sample.physical_tool,
            sample.section
        );
    }
}

/// AC-6 (packet 68): an active IMEX plan has already rewritten `ToolChange`
/// targets through `printer_extruder_id`; `physical_extruder_map` must be
/// skipped so the wire tool is not double-remapped to `T0`.
#[test]
fn imex_skips_physical_extruder_map() {
    let mut source = base_source();
    source.extend([
        ("is_imex".to_string(), ConfigValue::Bool(true)),
        (
            "printer_extruder_id".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("2".to_string()),
                ConfigValue::String("1".to_string()),
            ]),
        ),
        (
            "nozzle_diameter".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("0.4".to_string()),
                ConfigValue::String("0.6".to_string()),
            ]),
        ),
        (
            "filament_map".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("1".to_string()),
                ConfigValue::String("2".to_string()),
            ]),
        ),
        (
            "physical_extruder_map".to_string(),
            ConfigValue::List(vec![
                ConfigValue::String("1".to_string()),
                ConfigValue::String("0".to_string()),
            ]),
        ),
    ]);

    let (outcome, _) = slice(painted_two_tool_mesh(), source);
    let tools = exact_tool_lines(&outcome.gcode_text);
    assert!(
        tools.iter().any(|line| line == "T1"),
        "IMEX primary tool from printer_extruder_id [2, 1] is physical T1; got {tools:?}"
    );
    assert!(
        !tools.iter().any(|line| line == "T0"),
        "physical_extruder_map must not be applied on top of an active IMEX plan \
         (T1 must not be remapped to T0); got {tools:?}"
    );
}

/// G-code lines outside the `; CONFIG_BLOCK_START` .. `; CONFIG_BLOCK_END`
/// region, so two slices can be compared on their move/command body alone.
fn non_config_block_lines(gcode: &str) -> Vec<&str> {
    let mut in_block = false;
    let mut lines = Vec::new();
    for line in gcode.lines() {
        match line.trim() {
            "; CONFIG_BLOCK_START" => {
                in_block = true;
                continue;
            }
            "; CONFIG_BLOCK_END" => {
                in_block = false;
                continue;
            }
            _ => {}
        }
        if !in_block {
            lines.push(line);
        }
    }
    lines
}

/// AC-6 (packet 69): `nozzle_type = brass` + `required_nozzle_HRC = 50`
/// produces a non-fatal `NOZZLE_HRC_CHECKER` warning, discloses both keys in
/// `CONFIG_BLOCK`, leaves the non-`CONFIG_BLOCK` move/command lines identical
/// to the unchecked baseline, and a default slice emits no warning.
#[test]
fn nozzle_hrc_warning_end_to_end() {
    let mut checked_source = base_source();
    checked_source.insert(
        "nozzle_type".to_string(),
        ConfigValue::String("brass".to_string()),
    );
    checked_source.insert(
        "required_nozzle_HRC".to_string(),
        ConfigValue::String("50".to_string()),
    );
    let (checked, checked_events) = slice(single_cube_mesh(), checked_source);

    assert_eq!(
        checked.slice_warnings.len(),
        1,
        "brass (2) < required 50 must produce exactly one SliceWarning; got {:?}",
        checked.slice_warnings
    );
    let warning = &checked.slice_warnings[0];
    assert_eq!(warning.level, 3);
    assert_eq!(warning.error_code, "1000C002");
    assert_eq!(
        warning.msg,
        "the_actual_nozzle_hrc_smaller_than_the_required_nozzle_hrc"
    );
    assert_eq!(warning.params, vec!["0".to_string()]);

    let warning_index = checked_events
        .iter()
        .position(|event| event.event == ProgressEventType::SliceWarning)
        .unwrap_or_else(|| {
            panic!(
                "slice_warning must be emitted; events: {:?}",
                names(&checked_events)
            )
        });
    assert_eq!(
        checked_events
            .iter()
            .filter(|event| event.event == ProgressEventType::SliceWarning)
            .count(),
        1,
        "exactly one slice_warning event expected"
    );
    assert_eq!(
        checked_events[warning_index].warning.as_ref(),
        Some(warning),
        "the event must carry the same SliceWarning returned on the outcome"
    );
    assert_eq!(
        checked_events[warning_index].phase,
        Some(ProgressPhase::Postpass)
    );
    assert_eq!(checked_events[warning_index].status, ProgressStatus::Ok);
    assert_eq!(checked_events[warning_index].error, None);
    let complete_index = checked_events
        .iter()
        .position(|event| event.event == ProgressEventType::SliceComplete)
        .unwrap_or_else(|| {
            panic!(
                "slice_complete must be emitted; events: {:?}",
                names(&checked_events)
            )
        });
    assert!(
        warning_index < complete_index,
        "slice_warning must be emitted strictly before slice_complete; events: {:?}",
        names(&checked_events)
    );
    assert_eq!(
        checked_events[complete_index].degraded,
        Some(false),
        "an advisory nozzle-HRC warning must not set degraded"
    );
    assert_eq!(
        checked_events[complete_index].non_fatal_error_count,
        Some(0),
        "an advisory nozzle-HRC warning must not increment non_fatal_error_count"
    );

    assert!(
        checked
            .gcode_text
            .lines()
            .any(|line| line.trim() == "; nozzle_type = brass"),
        "CONFIG_BLOCK must disclose `; nozzle_type = brass`"
    );
    assert!(
        checked
            .gcode_text
            .lines()
            .any(|line| line.trim() == "; required_nozzle_HRC = 50"),
        "CONFIG_BLOCK must disclose `; required_nozzle_HRC = 50`"
    );

    let mut baseline_source = base_source();
    baseline_source.insert(
        "nozzle_type".to_string(),
        ConfigValue::String("undefine".to_string()),
    );
    baseline_source.insert(
        "required_nozzle_HRC".to_string(),
        ConfigValue::String("0".to_string()),
    );
    let (baseline, _) = slice(single_cube_mesh(), baseline_source);
    assert_eq!(
        non_config_block_lines(&checked.gcode_text),
        non_config_block_lines(&baseline.gcode_text),
        "a nozzle-HRC warning must not alter emitted move/command lines"
    );

    let (default_outcome, default_events) = slice(single_cube_mesh(), base_source());
    assert!(
        default_outcome.slice_warnings.is_empty(),
        "a default slice must carry no slice warnings"
    );
    assert_eq!(
        default_events
            .iter()
            .filter(|event| event.event == ProgressEventType::SliceWarning)
            .count(),
        0,
        "a default slice must emit zero slice_warning events"
    );
}
