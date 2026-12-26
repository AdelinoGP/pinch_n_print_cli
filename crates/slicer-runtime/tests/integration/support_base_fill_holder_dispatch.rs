//! Packet `orca-feature-gaps_61` Step 7: ADR-0076 `claim:support-base-fill`
//! holder dispatch, linker wiring, validation, per-region isolation, and
//! undeclared `support_base_pattern` ingestion.

#![allow(missing_docs)]

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use pnp_cli_locator::pnp_cli_bin;
use serde_json::{json, Value};
use slicer_config::IngestionWarning;
use slicer_ir::{ConfigValue, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, Transform3d};
use slicer_runtime::manifest::load_modules_from_roots;
use slicer_runtime::run::{prepare_prepass_context, run_slice, SliceRunOptions};
use slicer_wasm_host::selection::{
    build_layer_selection_index, LayerSelectionIndexInput, LayerSelectionModuleInput,
    LayerTargetSource, STAGES,
};
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    repo_root().join("modules").join("core-modules")
}

fn core_module_dirs_excluding(exclude: &str) -> Vec<PathBuf> {
    let root = core_modules_dir();
    let mut dirs: Vec<PathBuf> = fs::read_dir(&root)
        .expect("read core-modules dir")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.is_dir() && path.file_name().and_then(|name| name.to_str()) != Some(exclude)
        })
        .collect();
    dirs.sort();
    dirs
}

fn write_config(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    fs::write(
        &path,
        serde_json::to_string_pretty(value).expect("serialize config"),
    )
    .expect("write config");
    path
}

fn identity_matrix() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

fn translation_matrix(tx: f64) -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, tx, 0.0, 0.0, 1.0,
        ],
    }
}

fn box_mesh_object(id: &str, min: (f32, f32, f32), max: (f32, f32, f32)) -> ObjectMesh {
    let (x0, y0, z0) = min;
    let (x1, y1, z1) = max;
    let vertices = vec![
        Point3 {
            x: x0,
            y: y0,
            z: z0,
        },
        Point3 {
            x: x1,
            y: y0,
            z: z0,
        },
        Point3 {
            x: x1,
            y: y1,
            z: z0,
        },
        Point3 {
            x: x0,
            y: y1,
            z: z0,
        },
        Point3 {
            x: x0,
            y: y0,
            z: z1,
        },
        Point3 {
            x: x1,
            y: y0,
            z: z1,
        },
        Point3 {
            x: x1,
            y: y1,
            z: z1,
        },
        Point3 {
            x: x0,
            y: y1,
            z: z1,
        },
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet { vertices, indices },
        transform: identity_matrix(),
        world_z_extent: Some((z0, z1)),
        ..Default::default()
    }
}

fn append_box(object: &mut ObjectMesh, min: (f32, f32, f32), max: (f32, f32, f32)) {
    let extra = box_mesh_object("tmp", min, max);
    let offset = object.mesh.vertices.len() as u32;
    object.mesh.vertices.extend(extra.mesh.vertices);
    object
        .mesh
        .indices
        .extend(extra.mesh.indices.iter().map(|index| index + offset));
}

fn write_box_triangles(
    out: &mut Vec<u8>,
    count: &mut u32,
    min: (f32, f32, f32),
    max: (f32, f32, f32),
) {
    let (x0, y0, z0) = min;
    let (x1, y1, z1) = max;
    let vertices = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    let indices = [
        0usize, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
        6, 3, 0, 4, 3, 4, 7,
    ];
    for tri in indices.chunks_exact(3) {
        let a = vertices[tri[0]];
        let b = vertices[tri[1]];
        let c = vertices[tri[2]];
        let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
        let normal = [
            ab[1] * ac[2] - ab[2] * ac[1],
            ab[2] * ac[0] - ab[0] * ac[2],
            ab[0] * ac[1] - ab[1] * ac[0],
        ];
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        let normal = if length > 0.0 {
            [normal[0] / length, normal[1] / length, normal[2] / length]
        } else {
            [0.0, 0.0, 1.0]
        };
        for value in normal {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for vertex in [a, b, c] {
            for value in vertex {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out.extend_from_slice(&0u16.to_le_bytes());
        *count += 1;
    }
}

/// Binary STL of a 20 x 20 mm roof floating at z = 2..8 on a 6 x 6 mm base at
/// z = 0..1. The gap between base top and roof bottom produces free-air
/// support carrier layers; the base and roof layers produce on-model regions.
fn write_overhang_stl(path: &Path) {
    let mut body = vec![0u8; 80];
    let mut count = 0u32;
    write_box_triangles(&mut body, &mut count, (7.0, 7.0, 0.0), (13.0, 13.0, 1.0));
    write_box_triangles(&mut body, &mut count, (0.0, 0.0, 2.0), (20.0, 20.0, 8.0));
    let mut bytes = Vec::with_capacity(84 + count as usize * 50);
    bytes.extend_from_slice(&body[..80]);
    bytes.extend_from_slice(&count.to_le_bytes());
    bytes.extend_from_slice(&body[80..]);
    fs::write(path, bytes).expect("write overhang STL");
}

/// Two-object prepass fixture: each object is a floating 20 mm roof held above
/// a 6 mm base so the planner emits both on-model regions and free-air carrier
/// layers for each object.
fn two_object_overhang_mesh() -> Arc<MeshIR> {
    let build = |id: &str, offset_x: f64| {
        let mut object = box_mesh_object(id, (7.0, 7.0, 0.0), (13.0, 13.0, 1.0));
        append_box(&mut object, (0.0, 0.0, 2.0), (20.0, 20.0, 8.0));
        object.transform = translation_matrix(offset_x);
        object.world_z_extent = Some((0.0, 8.0));
        object
    };
    Arc::new(MeshIR {
        objects: vec![build("obj-body", 0.0), build("obj-honey", 25.0)],
        ..Default::default()
    })
}

fn load_stl_mesh(path: &Path) -> Arc<MeshIR> {
    Arc::new(slicer_model_io::load_model(path).expect("load STL model"))
}

fn wedge_mesh() -> Arc<MeshIR> {
    load_stl_mesh(&repo_root().join("resources").join("regression_wedge.stl"))
}

fn run_slice_quiet(
    mesh: Arc<MeshIR>,
    config_path: &Path,
    output_path: Option<&Path>,
    module_dirs: Vec<PathBuf>,
    no_integrated_modules: bool,
) -> Result<slicer_runtime::SliceOutcome, slicer_runtime::SliceRunError> {
    run_slice(SliceRunOptions {
        mesh,
        model_label: "support-base-fill-holder-dispatch".to_string(),
        config_path: Some(config_path.to_path_buf()),
        output_path: output_path.map(Path::to_path_buf),
        module_dirs,
        no_default_module_paths: true,
        no_integrated_modules,
        progress_events: false,
        ..SliceRunOptions::default()
    })
}

fn module_start_events(stderr: &str) -> Vec<(String, String)> {
    stderr
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|event| event["event"].as_str() == Some("module_start"))
        .filter_map(|event| {
            Some((
                event["stage"].as_str()?.to_string(),
                event["module_id"].as_str()?.to_string(),
            ))
        })
        .collect()
}

fn parse_axis(token: &str, prefix: char) -> Option<f64> {
    token
        .strip_prefix(prefix)
        .or_else(|| token.strip_prefix(prefix.to_ascii_lowercase()))
        .and_then(|value| value.parse::<f64>().ok())
}

fn parse_xy(line: &str) -> Option<(f64, f64)> {
    let mut x = None;
    let mut y = None;
    for token in line.split_whitespace() {
        if let Some(value) = parse_axis(token, 'X') {
            x = Some(value);
        } else if let Some(value) = parse_axis(token, 'Y') {
            y = Some(value);
        }
    }
    match (x, y) {
        (Some(x), Some(y)) => Some((x, y)),
        _ => None,
    }
}

fn line_has_extrusion(line: &str) -> bool {
    line.split_whitespace()
        .any(|token| token.starts_with('E') || token.starts_with('e'))
}

struct SupportGcodeStats {
    runs: usize,
    directions: Vec<f64>,
}

fn parse_support_gcode(gcode: &str) -> SupportGcodeStats {
    let mut in_support = false;
    let mut in_run = false;
    let mut current: Option<(f64, f64)> = None;
    let mut runs = 0usize;
    let mut directions = Vec::new();
    for raw in gcode.lines() {
        let line = raw.trim();
        if line.starts_with(";TYPE:") {
            in_support = line == ";TYPE:Support";
            in_run = false;
            current = None;
            continue;
        }
        if !in_support || line.is_empty() || line.starts_with(';') {
            continue;
        }
        let is_g0 = line.starts_with("G0 ") || line.starts_with("G0\t");
        let is_g1 = line.starts_with("G1 ") || line.starts_with("G1\t");
        if is_g0 {
            if let Some(position) = parse_xy(line) {
                current = Some(position);
                in_run = false;
            }
            continue;
        }
        if !is_g1 {
            continue;
        }
        let Some(position) = parse_xy(line) else {
            continue;
        };
        if !line_has_extrusion(line) {
            current = Some(position);
            in_run = false;
            continue;
        }
        if !in_run {
            runs += 1;
            in_run = true;
            current = Some(position);
            continue;
        }
        if let Some(previous) = current {
            let dx = position.0 - previous.0;
            let dy = position.1 - previous.1;
            let length = (dx * dx + dy * dy).sqrt();
            if length >= 0.5 {
                let mut degrees = dy.atan2(dx).to_degrees();
                degrees = ((degrees % 180.0) + 180.0) % 180.0;
                directions.push(degrees);
            }
        }
        current = Some(position);
    }
    SupportGcodeStats { runs, directions }
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let delta = (a - b).abs();
    delta.min(180.0 - delta)
}

#[test]
fn holder_manifests() {
    let report = load_modules_from_roots(&[core_modules_dir()]).expect("load core modules");
    let module = |id: &str| {
        report
            .modules
            .iter()
            .find(|module| module.id() == id)
            .unwrap_or_else(|| panic!("missing loaded module {id}"))
    };

    for id in [
        "com.core.traditional-support-body",
        "com.core.traditional-support-body-honeycomb",
    ] {
        let holder = module(id);
        assert_eq!(holder.stage(), "Layer::Support", "{id} stage");
        let claims: BTreeSet<&str> = holder.claims().iter().map(String::as_str).collect();
        assert!(
            claims.contains("support-family:traditional"),
            "{id} family claim"
        );
        assert!(
            claims.contains("claim:support-base-fill"),
            "{id} base-fill claim"
        );
        assert!(
            !claims.contains("support-generator"),
            "{id} must not hold support-generator"
        );
    }

    let linker = module("com.core.support-linker");
    assert_eq!(linker.stage(), "Layer::SupportPostProcess");
    assert_eq!(linker.claims(), &["claim:support-link".to_string()]);
    assert!(linker.ir_reads().iter().any(|read| read == "SupportIR"));
    assert!(linker.ir_reads().iter().any(|read| read == "SupportPlanIR"));
    assert!(linker.ir_writes().iter().any(|write| write == "SupportIR"));

    for loaded in &report.modules {
        assert!(
            !loaded
                .config_keys()
                .iter()
                .any(|key| key == "support_base_pattern"),
            "{} still declares the undeclared support_base_pattern key",
            loaded.id()
        );
    }
}

#[test]
fn honeycomb_end_to_end() {
    let dir = TempDir::new().expect("temp dir");
    let stl = dir.path().join("overhang.stl");
    write_overhang_stl(&stl);
    let config = write_config(
        dir.path(),
        "honeycomb.json",
        &json!({
            "enable_support": true,
            "support_base_fill_holder": "traditional-support-body-honeycomb",
            "support_angle": 0.0,
            "support_base_pattern_spacing": 2.5,
            "support_type": "normal(auto)",
            "line_width": 0.4,
            "layer_height": 0.2,
            "nozzle_diameter": 0.4
        }),
    );
    let linked_gcode = dir.path().join("linked.gcode");
    let bin = pnp_cli_bin();
    let proc = Command::new(&bin)
        .args(["slice", "--model"])
        .arg(&stl)
        .args(["--config"])
        .arg(&config)
        .args(["--output"])
        .arg(&linked_gcode)
        .arg("--module-dir")
        .arg(core_modules_dir())
        .args(["--no-default-module-paths", "--instrument-stderr"])
        .output()
        .expect("pnp_cli must execute");
    let stderr = String::from_utf8_lossy(&proc.stderr);
    assert!(
        proc.status.success(),
        "pnp_cli slice with honeycomb holder must exit 0:\n{stderr}"
    );
    assert!(linked_gcode.exists(), "linked G-code must be written");

    let events = module_start_events(&stderr);
    let support_modules: BTreeSet<&str> = events
        .iter()
        .filter(|(stage, _)| stage == "Layer::Support")
        .map(|(_, module_id)| module_id.as_str())
        .collect();
    assert!(
        support_modules.contains("com.core.traditional-support-body-honeycomb"),
        "honeycomb holder must be dispatched at Layer::Support; observed {support_modules:?}"
    );
    assert!(
        !support_modules.contains("com.core.traditional-support-body"),
        "unselected body holder must never be dispatched; observed {support_modules:?}"
    );
    assert!(
        events.iter().any(|(stage, module_id)| {
            stage == "Layer::SupportPostProcess" && module_id == "com.core.support-linker"
        }),
        "support-linker must run at Layer::SupportPostProcess; events: {events:?}"
    );

    let linked_text = fs::read_to_string(&linked_gcode).expect("read linked G-code");
    let linked = parse_support_gcode(&linked_text);
    assert!(
        linked.runs > 0 && !linked.directions.is_empty(),
        "expected linked honeycomb support extrusions in G-code"
    );
    // Honeycomb walls are {0, 60, 120}° at support_angle = 0; boundary
    // connectors along the axis-aligned support boundary add 90° segments.
    let allowed = [0.0, 60.0, 90.0, 120.0];
    for direction in &linked.directions {
        assert!(
            allowed
                .iter()
                .any(|target| angle_delta(*direction, *target) < 0.6),
            "unexpected honeycomb support G-code segment direction {direction}"
        );
    }
    for target in [60.0, 120.0] {
        assert!(
            linked
                .directions
                .iter()
                .any(|direction| angle_delta(*direction, target) < 0.6),
            "hex wall direction {target} must appear in support G-code: {:?}",
            linked.directions
        );
    }

    // Without support-linker the same raw honeycomb walls emit as more
    // disconnected support paths; linking must strictly reduce the path runs.
    let unlinked_gcode = dir.path().join("unlinked.gcode");
    let module_dirs = core_module_dirs_excluding("support-linker");
    let mut unlinked = Command::new(&bin);
    unlinked
        .args(["slice", "--model"])
        .arg(&stl)
        .args(["--config"])
        .arg(&config)
        .args(["--output"])
        .arg(&unlinked_gcode)
        .arg("--no-default-module-paths")
        .arg("--no-integrated-modules");
    for module_dir in &module_dirs {
        unlinked.arg("--module-dir").arg(module_dir);
    }
    let proc = unlinked.output().expect("unlinked pnp_cli must execute");
    let stderr = String::from_utf8_lossy(&proc.stderr);
    assert!(
        proc.status.success(),
        "pnp_cli slice without support-linker must exit 0:\n{stderr}"
    );
    let unlinked_text = fs::read_to_string(&unlinked_gcode).expect("read unlinked G-code");
    let unlinked_stats = parse_support_gcode(&unlinked_text);
    assert!(
        unlinked_stats.runs > 0,
        "expected raw honeycomb support paths without the linker"
    );
    assert!(
        linked.runs < unlinked_stats.runs,
        "support-linker must reduce support path runs: linked={} unlinked={}",
        linked.runs,
        unlinked_stats.runs
    );
}

#[test]
fn invalid_holder_validation() {
    let dir = TempDir::new().expect("temp dir");
    let mesh = wedge_mesh();

    let missing = write_config(
        dir.path(),
        "missing-holder.json",
        &json!({
            "enable_support": true,
            "support_base_fill_holder": "com.core.does-not-exist"
        }),
    );
    let error = run_slice_quiet(
        Arc::clone(&mesh),
        &missing,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect_err("an unloaded holder must fail startup validation");
    let message = error.to_string();
    assert!(
        message.contains("UnmatchedClaimHolder"),
        "expected UnmatchedClaimHolder, got: {message}"
    );
    assert!(
        message.contains("claim:support-base-fill"),
        "expected claim:support-base-fill in diagnostic, got: {message}"
    );

    let non_holder = write_config(
        dir.path(),
        "non-holder.json",
        &json!({
            "enable_support": true,
            "support_base_fill_holder": "traditional-support"
        }),
    );
    let error = run_slice_quiet(
        Arc::clone(&mesh),
        &non_holder,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect_err("a loaded module without claim:support-base-fill must fail validation");
    let message = error.to_string();
    assert!(
        message.contains("ClaimHolderDoesNotDeclareClaim"),
        "expected ClaimHolderDoesNotDeclareClaim, got: {message}"
    );
    assert!(
        message.contains("claim:support-base-fill"),
        "expected claim:support-base-fill in diagnostic, got: {message}"
    );

    let disabled = write_config(
        dir.path(),
        "disabled.json",
        &json!({
            "enable_support": false,
            "support_base_fill_holder": "com.core.does-not-exist"
        }),
    );
    run_slice_quiet(
        Arc::clone(&mesh),
        &disabled,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect("disabled support must skip base-fill holder validation");

    let tree = write_config(
        dir.path(),
        "tree.json",
        &json!({
            "enable_support": true,
            "support_family": "tree",
            "support_base_fill_holder": "com.core.does-not-exist"
        }),
    );
    run_slice_quiet(
        Arc::clone(&mesh),
        &tree,
        None,
        vec![core_modules_dir()],
        false,
    )
    .expect("tree family must skip traditional base-fill holder validation");

    let removed = write_config(
        dir.path(),
        "removed.json",
        &json!({
            "enable_support": true,
            "support_base_fill_holder": "traditional-support-body-honeycomb"
        }),
    );
    let module_dirs = core_module_dirs_excluding("traditional-support-body-honeycomb");
    let error = run_slice_quiet(mesh, &removed, None, module_dirs, true)
        .expect_err("removing the configured holder module must fail validation");
    let message = error.to_string();
    assert!(
        message.contains("UnmatchedClaimHolder"),
        "expected UnmatchedClaimHolder when the holder module is absent, got: {message}"
    );
    assert!(
        message.contains("claim:support-base-fill"),
        "expected claim:support-base-fill in diagnostic, got: {message}"
    );
}

#[test]
fn per_region_holder_isolation() {
    let mesh = two_object_overhang_mesh();
    let mut config_source: HashMap<String, ConfigValue> = HashMap::new();
    for (key, value) in [
        ("enable_support", ConfigValue::Bool(true)),
        (
            "support_type",
            ConfigValue::String("normal(auto)".to_string()),
        ),
        ("support_angle", ConfigValue::Float(0.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        (
            "object_config:obj-honey:support_base_fill_holder",
            ConfigValue::String("traditional-support-body-honeycomb".to_string()),
        ),
        (
            "object_config:obj-body:support_base_fill_holder",
            ConfigValue::String("traditional-support-body".to_string()),
        ),
    ] {
        config_source.insert(key.to_string(), value);
    }

    let ctx = prepare_prepass_context(
        mesh,
        config_source,
        Vec::new(),
        &[core_modules_dir()],
        true,
        false,
    )
    .expect("prepass context must build for two-object overhang fixture");

    let region_map = ctx
        .blackboard
        .region_map()
        .expect("prepass must commit RegionMapIR");
    let mut seen_objects = BTreeSet::new();
    for key in region_map.entries.keys() {
        let holder = region_map.config_for(key).support_base_fill_holder();
        match key.object_id.as_str() {
            "obj-honey" => {
                seen_objects.insert("obj-honey");
                assert_eq!(
                    holder, "traditional-support-body-honeycomb",
                    "obj-honey must resolve to the honeycomb holder"
                );
            }
            "obj-body" => {
                seen_objects.insert("obj-body");
                assert_eq!(
                    holder, "traditional-support-body",
                    "obj-body must resolve to the traditional body holder"
                );
            }
            other => panic!("unexpected object in region map: {other}"),
        }
    }
    assert_eq!(
        seen_objects,
        BTreeSet::from(["obj-body", "obj-honey"]),
        "both objects must resolve their own per-object holder override"
    );

    let plan = ctx
        .blackboard
        .support_plan()
        .expect("prepass must commit SupportPlanIR");
    let planned_objects: BTreeSet<&str> = plan
        .entries
        .iter()
        .map(|entry| entry.object_id.as_str())
        .collect();
    assert_eq!(
        planned_objects,
        BTreeSet::from(["obj-body", "obj-honey"]),
        "support plan must carry entries for both objects"
    );
    let carrier_layer = plan
        .entries
        .iter()
        .filter(|entry| {
            entry
                .roles
                .iter()
                .any(|role| role.role == slicer_ir::SupportPlanRole::SupportBody)
        })
        .map(|entry| entry.global_layer_index as u32)
        .min()
        .expect("plan must carry at least one support body layer");

    // Build the selection index against a slice whose on-model rows are
    // removed on one planned layer, so that layer is a free-air support
    // carrier layer while every other layer keeps its on-model sliced rows.
    let mut slices: Vec<slicer_ir::SliceIR> = ctx
        .blackboard
        .slice_ir()
        .map(|slices| slices.as_slice().to_vec())
        .unwrap_or_default();
    for slice in &mut slices {
        if slice.global_layer_index == carrier_layer {
            slice
                .regions
                .retain(|region| region.object_id != "obj-body" && region.object_id != "obj-honey");
        }
    }
    let modules: Vec<LayerSelectionModuleInput> = ctx
        .plan
        .per_layer_stages
        .iter()
        .filter(|stage| {
            STAGES
                .iter()
                .any(|spec| spec.stage_id == stage.stage_id.as_str() && spec.tier_id == "layer")
        })
        .flat_map(|stage| {
            stage.modules.iter().map(|module| {
                // exhaustive: selection-index fixture pins every module identity field so a new dispatch input fails here.
                LayerSelectionModuleInput {
                    stage_id: stage.stage_id.as_str(),
                    module_id: module.module_id().as_str(),
                    claims: module.claims(),
                    paint_semantics: Some(module.region_split_semantics()),
                    invocation_config: module.config_view().as_ref(),
                }
            })
        })
        .collect();
    // exhaustive: selection-index fixture wires the complete prepass context so a new index input cannot silently default.
    let index = build_layer_selection_index(LayerSelectionIndexInput {
        stage_roster: STAGES,
        global_layers: ctx.plan.global_layers.as_slice(),
        modules: &modules,
        slices: &slices,
        region_map: Some(region_map.as_ref()),
        support_plan: Some(plan.as_ref()),
        perimeters: &[],
        scoped_config: None,
    })
    .expect("layer selection index must build");

    for (module_id, expected_object) in [
        ("com.core.traditional-support-body-honeycomb", "obj-honey"),
        ("com.core.traditional-support-body", "obj-body"),
    ] {
        let mut model_objects = BTreeSet::new();
        let mut carrier_objects = BTreeSet::new();
        for layer in ctx.plan.global_layers.iter() {
            let selection = index
                .selection_for(layer.index, module_id)
                .unwrap_or_else(|| {
                    panic!("missing selection for {module_id} layer {}", layer.index)
                });
            for target in &selection.targets {
                match &target.source {
                    LayerTargetSource::Model { key, .. } => {
                        assert_ne!(
                            layer.index, carrier_layer,
                            "{module_id} must not receive a model target on the carrier layer"
                        );
                        model_objects.insert(key.object_id.clone());
                    }
                    LayerTargetSource::SupportCarrier { object_id, .. } => {
                        assert_eq!(
                            layer.index, carrier_layer,
                            "{module_id} carrier target must only appear on the free-air layer"
                        );
                        carrier_objects.insert(object_id.clone());
                    }
                    LayerTargetSource::Raft { .. } | LayerTargetSource::AnchoredStage { .. } => {}
                }
            }
        }
        assert_eq!(
            model_objects,
            BTreeSet::from([expected_object.to_string()]),
            "{module_id} must receive only its own on-model sliced region"
        );
        assert_eq!(
            carrier_objects,
            BTreeSet::from([expected_object.to_string()]),
            "{module_id} must receive only its own free-air support carrier region"
        );
    }
}

#[test]
fn undeclared_enum_key_is_ignored() {
    let dir = TempDir::new().expect("temp dir");
    let config = write_config(
        dir.path(),
        "legacy-pattern.json",
        &json!({
            "enable_support": true,
            "support_base_pattern": "honeycomb"
        }),
    );
    let outcome = run_slice_quiet(wedge_mesh(), &config, None, vec![core_modules_dir()], false)
        .expect("imported support_base_pattern must not fail ingestion or slicing");
    assert!(
        outcome.ingestion_warnings.iter().any(|warning| matches!(
            warning,
            IngestionWarning::UnrecognizedKey { wire_key, .. }
                if wire_key == "support_base_pattern"
        )),
        "support_base_pattern must be dropped as an unrecognized key: {:?}",
        outcome.ingestion_warnings
    );
    let region_map = outcome.region_map.expect("slice must commit RegionMapIR");
    assert!(!region_map.entries.is_empty());
    for key in region_map.entries.keys() {
        assert_eq!(
            region_map.config_for(key).support_base_fill_holder(),
            "traditional-support-body",
            "undeclared support_base_pattern must not alter default holder selection"
        );
    }
    let host_runtime_keys = slicer_ir::resolved_config::HOST_RUNTIME_KEYS
        .iter()
        .map(|row| row.key)
        .collect::<BTreeSet<_>>();
    assert!(host_runtime_keys.contains("support_base_fill_holder"));
    assert!(!host_runtime_keys.contains("support_base_pattern"));
}
