//! Support-preview verb contract tests.

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use slicer_ir::{
    ConfigValue, ExPolygon, GlobalLayer, Point2, Polygon, SupportGeometryIR, SupportGeometryKey,
    SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion,
    CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION, CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION,
};
use tempfile::TempDir;

#[path = "../src/support_preview.rs"]
mod support_preview;

use support_preview::{build_preview_doc, run_support_preview};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("pnp-cli has a parent crate directory")
        .parent()
        .expect("crates has a workspace root")
        .to_path_buf()
}

fn fixture_path() -> PathBuf {
    workspace_root()
        .join("resources")
        .join("bridge_support_enforcers.3mf")
}

fn module_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn config_source(support_enabled: bool) -> HashMap<String, ConfigValue> {
    HashMap::from([(
        "enable_support".to_owned(),
        ConfigValue::Bool(support_enabled),
    )])
}

fn write_config(tmp: &TempDir, support_enabled: bool) -> PathBuf {
    let path = tmp.path().join("config.json");
    let json = serde_json::json!({ "enable_support": support_enabled });
    fs::write(
        &path,
        serde_json::to_vec(&json).expect("config JSON serialization"),
    )
    .expect("write config");
    path
}

// Copy the support fixture with an added Metadata/project_settings.config
// sidecar, exactly like the GUI's plate export (translated config merged into
// the 3MF). Returns the rewritten file's path.
fn write_fixture_with_sidecar(tmp: &TempDir, sidecar_json: &str) -> PathBuf {
    let path = tmp.path().join("fixture-with-sidecar.3mf");
    let file = fs::File::open(fixture_path()).expect("open support fixture");
    let mut archive = zip::ZipArchive::new(file).expect("open fixture zip");
    let out = fs::File::create(&path).expect("create rewritten 3MF");
    let mut writer = zip::ZipWriter::new(out);
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("fixture zip entry");
        // The fixture may already carry a sidecar; ours must win, so the
        // copied entry is dropped and the new one is written last.
        if entry.name() == "Metadata/project_settings.config" {
            continue;
        }
        let mut contents = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut contents).expect("read fixture zip entry");
        writer
            .start_file(
                entry.name().to_owned(),
                zip::write::SimpleFileOptions::default(),
            )
            .expect("start fixture zip entry");
        std::io::Write::write_all(&mut writer, &contents).expect("write fixture zip entry");
    }
    writer
        .start_file(
            "Metadata/project_settings.config",
            zip::write::SimpleFileOptions::default(),
        )
        .expect("start sidecar entry");
    std::io::Write::write_all(&mut writer, sidecar_json.as_bytes()).expect("write sidecar entry");
    writer.finish().expect("finalize rewritten 3MF");
    path
}

fn read_doc(path: &Path) -> Value {
    serde_json::from_slice(&fs::read(path).expect("read preview JSON")).expect("parse preview JSON")
}

fn snapshot_tree(root: &Path) -> BTreeSet<PathBuf> {
    fn visit(path: &Path, root: &Path, paths: &mut BTreeSet<PathBuf>) {
        for entry in fs::read_dir(path).expect("read snapshot directory") {
            let entry = entry.expect("read snapshot entry");
            let path = entry.path();
            paths.insert(
                path.strip_prefix(root)
                    .expect("snapshot path under root")
                    .to_path_buf(),
            );
            if path.is_dir() {
                visit(&path, root, paths);
            }
        }
    }

    let mut paths = BTreeSet::new();
    visit(root, root, &mut paths);
    paths
}

fn prepared_context(support_enabled: bool) -> slicer_runtime::PrepassContext {
    let mesh = slicer_model_io::load_model(&fixture_path()).expect("load support fixture");
    slicer_runtime::prepare_prepass_context(
        Arc::new(mesh),
        config_source(support_enabled),
        Vec::new(),
        &[module_dir()],
        true,
        false,
    )
    .expect("prepare support preview context")
}

/// Global layer count `prepare_prepass_context` plans for
/// `resources/bridge_support_enforcers.3mf` under its sidecar config.
///
/// The support-visibility tests cross-check the emitted `layer_count` against
/// this named value, so a fixture or planner change fails loudly instead of
/// leaving a bare magic number that can drift.
const FIXTURE_LAYER_COUNT: u64 = 40;

/// Internal units are 10⁴ × mm, so a raw-unit coordinate for this fixture
/// would be ≥ 10⁴ and must fail this bound.
const MAX_PLAUSIBLE_MM: f64 = 1000.0;

fn assert_finite_point(point: &Value, context: &str) {
    let pair = point
        .as_array()
        .unwrap_or_else(|| panic!("{context} must be [x, y]"));
    assert_eq!(pair.len(), 2, "{context} must have two coordinates");
    for coordinate in pair {
        assert!(
            coordinate.as_f64().is_some_and(f64::is_finite),
            "{context} coordinate must be finite"
        );
    }
}

fn assert_finite_support(layer: &Value, layer_index: usize) {
    let support = layer["support"]
        .as_array()
        .expect("support must be an array");
    for (polygon_index, polygon) in support.iter().enumerate() {
        let contour = polygon["contour"]
            .as_array()
            .expect("contour must be an array");
        for (point_index, point) in contour.iter().enumerate() {
            assert_finite_point(
                point,
                &format!("layers[{layer_index}].support[{polygon_index}].contour[{point_index}]"),
            );
        }
        let holes = polygon["holes"].as_array().expect("holes must be an array");
        for (hole_index, hole) in holes.iter().enumerate() {
            for (point_index, point) in hole
                .as_array()
                .expect("hole must be an array")
                .iter()
                .enumerate()
            {
                assert_finite_point(
                    point,
                    &format!(
                        "layers[{layer_index}].support[{polygon_index}].holes[{hole_index}][{point_index}]"
                    ),
                );
            }
        }
    }
}

fn unit_square() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(1.0, 0.0),
                Point2::from_mm(1.0, 1.0),
                Point2::from_mm(0.0, 1.0),
            ],
        },
        holes: Vec::new(),
    }
}

#[test]
fn preview_json_schema_and_nonempty_support() {
    let tmp = TempDir::new().expect("tempdir");
    let output = tmp.path().join("support-preview.json");
    let config = write_config(&tmp, true);

    if let Err(error) = run_support_preview(
        &fixture_path(),
        &output,
        Some(&config),
        &[module_dir()],
        true,
    ) {
        panic!("support preview failed: {error}");
    }
    let doc = read_doc(&output);
    assert_eq!(doc["schema_version"], "1.2.0");
    assert_eq!(doc["units"], "mm");
    assert_eq!(doc["layer_count"], FIXTURE_LAYER_COUNT);

    let layers = doc["layers"].as_array().expect("layers must be an array");
    assert!(!layers.is_empty());
    assert!(
        layers.iter().any(|layer| {
            layer["support"]
                .as_array()
                .is_some_and(|support| !support.is_empty())
        }),
        "at least one layer must contain support"
    );
    assert!(
        layers.iter().any(|layer| {
            layer["support_body"]
                .as_array()
                .is_some_and(|support_body| !support_body.is_empty())
        }),
        "at least one layer must contain support_body"
    );

    let mut has_nonempty_contour = false;
    for (layer_index, layer) in layers.iter().enumerate() {
        assert!(
            layer["layer_index"]
                .as_u64()
                .is_some_and(|index| u32::try_from(index).is_ok()),
            "layer_index must be a u32 JSON number"
        );
        assert!(
            layer["z_mm"]
                .as_f64()
                .is_some_and(|z| z.is_finite() && z > 0.0),
            "z_mm must be finite and positive"
        );
        assert_finite_support(layer, layer_index);
        if layer["support"].as_array().is_some_and(|support| {
            support.iter().any(|polygon| {
                polygon["contour"]
                    .as_array()
                    .is_some_and(|contour| !contour.is_empty())
            })
        }) {
            has_nonempty_contour = true;
        }
    }
    assert!(has_nonempty_contour, "a support contour must be non-empty");
}

#[test]
fn coordinates_are_mm_not_internal_units() {
    let tmp = TempDir::new().expect("tempdir");
    let output = tmp.path().join("support-preview.json");
    let config = write_config(&tmp, true);
    if let Err(error) = run_support_preview(
        &fixture_path(),
        &output,
        Some(&config),
        &[module_dir()],
        true,
    ) {
        panic!("support preview failed: {error}");
    }
    let doc = read_doc(&output);

    let ctx = prepared_context(true);
    let geometry = ctx
        .blackboard
        .support_geometry()
        .expect("support geometry must be produced");
    let global_layers = ctx.plan.global_layers.as_ref();

    let mut expected: HashMap<u32, Vec<(f64, f64)>> = HashMap::new();
    for (key, polygons) in &geometry.entries {
        if key.global_support_layer_index == u32::MAX {
            continue;
        }
        let points = expected.entry(key.global_support_layer_index).or_default();
        for polygon in polygons {
            for point in &polygon.contour.points {
                let (x, y) = point.to_mm();
                points.push((x as f64, y as f64));
            }
            for hole in &polygon.holes {
                for point in &hole.points {
                    let (x, y) = point.to_mm();
                    points.push((x as f64, y as f64));
                }
            }
        }
    }

    let layers = doc["layers"].as_array().expect("layers must be an array");
    let mut matched_points = 0usize;
    for layer in layers {
        let layer_index = layer["layer_index"].as_u64().expect("layer index") as usize;
        assert!(layer_index < global_layers.len());
        let emitted_z = layer["z_mm"].as_f64().expect("z_mm");
        assert!((emitted_z - global_layers[layer_index].z as f64).abs() < 1e-6);
        for polygon in layer["support"].as_array().expect("support") {
            let mut points = Vec::new();
            points.extend(polygon["contour"].as_array().expect("contour").iter());
            for hole in polygon["holes"].as_array().expect("holes") {
                points.extend(hole.as_array().expect("hole").iter());
            }
            for point in points {
                let pair = point.as_array().expect("point pair");
                let x = pair[0].as_f64().expect("x");
                let y = pair[1].as_f64().expect("y");
                assert!(
                    x.abs() < MAX_PLAUSIBLE_MM && y.abs() < MAX_PLAUSIBLE_MM,
                    "coordinates must be in mm, got ({x}, {y})"
                );
                let candidates = expected
                    .get_mut(&(layer_index as u32))
                    .expect("emitted layer must have raw support geometry");
                let match_index = candidates.iter().position(|(expected_x, expected_y)| {
                    (x - expected_x).abs() < 1e-6 && (y - expected_y).abs() < 1e-6
                });
                assert!(
                    match_index.is_some(),
                    "emitted point ({x}, {y}) must match raw units converted to mm; first candidate: {:?}",
                    candidates.first()
                );
                candidates.remove(match_index.expect("matched point"));
                matched_points += 1;
            }
        }
    }
    assert!(
        matched_points > 0,
        "the match loop must consume at least one emitted point, otherwise the \
         mm-vs-unit check and the all-points-emitted check both pass vacuously"
    );
    assert!(
        expected.values().all(Vec::is_empty),
        "all raw points must be emitted"
    );
}

#[test]
fn support_body_carries_actual_support_structures() {
    let tmp = TempDir::new().expect("tempdir");
    let output = tmp.path().join("support-preview.json");
    let config = write_config(&tmp, true);

    if let Err(error) = run_support_preview(
        &fixture_path(),
        &output,
        Some(&config),
        &[module_dir()],
        true,
    ) {
        panic!("support preview failed: {error}");
    }
    let doc = read_doc(&output);
    assert_eq!(doc["schema_version"], "1.2.0");

    let layers = doc["layers"].as_array().expect("layers must be an array");
    let mut body_polygons = 0usize;
    let mut body_points = 0usize;
    for layer in layers {
        let body = layer["support_body"]
            .as_array()
            .expect("support_body must be an array");
        body_polygons += body.len();
        for polygon in body {
            body_points += polygon["contour"]
                .as_array()
                .expect("contour must be an array")
                .len();
        }
    }
    assert!(
        body_polygons > 0,
        "the plan must produce support_body polygons"
    );
    assert!(
        body_points > 0,
        "support_body polygons must have contour points"
    );

    // The support body is the actual support structure, not the model's own
    // cross-sections: for the bridge fixture the body spans the gap between
    // the two enforcer blocks, so its x-extent must be strictly inside the
    // model's x-extent on the same layer.
    let layer_with_body = layers
        .iter()
        .find(|layer| {
            layer["support_body"]
                .as_array()
                .is_some_and(|body| !body.is_empty())
        })
        .expect("a layer with support_body must exist");
    let model_xs: Vec<f64> = layer_with_body["support"]
        .as_array()
        .expect("support")
        .iter()
        .flat_map(|polygon| {
            polygon["contour"]
                .as_array()
                .expect("contour")
                .iter()
                .map(|point| point[0].as_f64().expect("x"))
        })
        .collect();
    let body_xs: Vec<f64> = layer_with_body["support_body"]
        .as_array()
        .expect("support_body")
        .iter()
        .flat_map(|polygon| {
            polygon["contour"]
                .as_array()
                .expect("contour")
                .iter()
                .map(|point| point[0].as_f64().expect("x"))
        })
        .collect();
    let model_min = model_xs.iter().cloned().fold(f64::INFINITY, f64::min);
    let model_max = model_xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    let body_min = body_xs.iter().cloned().fold(f64::INFINITY, f64::min);
    let body_max = body_xs.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
    assert!(
        body_min > model_min && body_max < model_max,
        "support_body x-extent [{body_min}, {body_max}] must lie strictly inside \
         the model cross-section x-extent [{model_min}, {model_max}]"
    );
}

#[test]
fn build_preview_doc_merges_plan_body_regions_per_layer() {
    let mut entries = HashMap::new();
    for layer_index in 0..2 {
        entries.insert(
            SupportGeometryKey {
                global_support_layer_index: layer_index,
                object_id: format!("obj-{layer_index}"),
                region_id: 0,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
            vec![unit_square()],
        );
    }
    let geometry = SupportGeometryIR {
        schema_version: CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION,
        support_layer_height_mm: 0.2,
        support_top_z_distance: 0.1,
        entries,
    };
    let global_layers: Vec<_> = (0..3)
        .map(|index| GlobalLayer {
            index,
            z: 0.2 * (index + 1) as f32,
            ..GlobalLayer::default()
        })
        .collect();

    let body = |x: f32| ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x, 0.0),
                Point2::from_mm(x + 1.0, 0.0),
                Point2::from_mm(x + 1.0, 1.0),
                Point2::from_mm(x, 1.0),
            ],
        },
        holes: Vec::new(),
    };
    let plan = SupportPlanIR {
        schema_version: CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION,
        entries: vec![
            // The fixture pins every plan-entry field, so the emitted document
            // shape is fully determined by this literal.
            // exhaustive: fixture pins every field
            slicer_ir::SupportPlanEntry {
                global_layer_index: 0,
                object_id: "obj-0".to_owned(),
                region_id: 0,
                family_id: "tree".to_owned(),
                demand_ids: Vec::new(),
                body_ids: Vec::new(),
                anchor_layer_index: 0,
                anchor_z: 0,
                roles: vec![SupportPlanRoleRegion {
                    role: SupportPlanRole::SupportBody,
                    regions: vec![body(5.0)],
                }],
                skeleton: None,
                capabilities: Vec::new(),
                provenance: Vec::new(),
                decline_reason: None,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
            // Raft prefix entries carry no geometry and must be skipped.
            // exhaustive: fixture pins every field (skipped sentinel entry)
            slicer_ir::SupportPlanEntry {
                global_layer_index: -1,
                object_id: "obj-0".to_owned(),
                region_id: 0,
                family_id: "tree".to_owned(),
                demand_ids: Vec::new(),
                body_ids: Vec::new(),
                anchor_layer_index: 0,
                anchor_z: 0,
                roles: vec![SupportPlanRoleRegion {
                    role: SupportPlanRole::SupportBody,
                    regions: vec![body(9.0)],
                }],
                skeleton: None,
                capabilities: Vec::new(),
                provenance: Vec::new(),
                decline_reason: None,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
        ],
        raft_plan: None,
    };

    let doc = build_preview_doc(&geometry, &plan, &global_layers);
    assert_eq!(doc.schema_version, "1.2.0");
    let layer_0 = doc
        .layers
        .iter()
        .find(|layer| layer.layer_index == 0)
        .expect("layer 0 must exist");
    assert_eq!(layer_0.support_body.len(), 1);
    assert_eq!(layer_0.support_body[0].contour[0], [5.0, 0.0]);
    assert!(
        doc.layers
            .iter()
            .all(|layer| layer.layer_index != 1 || layer.support_body.is_empty()),
        "layer 1 has no plan entry and must carry no support_body"
    );
    assert!(
        doc.layers
            .iter()
            .all(|layer| layer.support_interface.is_empty()),
        "a body-only plan must carry no support_interface regions"
    );
}

#[test]
fn interface_role_regions_land_in_support_interface() {
    let mut entries = HashMap::new();
    entries.insert(
        SupportGeometryKey {
            global_support_layer_index: 0,
            object_id: "obj-0".to_owned(),
            region_id: 0,
            // chain-empty fixture source: unpainted region
            variant_chain: Vec::new(),
        },
        vec![unit_square()],
    );
    let geometry = SupportGeometryIR {
        schema_version: CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION,
        support_layer_height_mm: 0.2,
        support_top_z_distance: 0.1,
        entries,
    };
    let global_layers: Vec<_> = (0..3)
        .map(|index| GlobalLayer {
            index,
            z: 0.2 * (index + 1) as f32,
            ..GlobalLayer::default()
        })
        .collect();

    let square = |x: f32| ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x, 0.0),
                Point2::from_mm(x + 1.0, 0.0),
                Point2::from_mm(x + 1.0, 1.0),
                Point2::from_mm(x, 1.0),
            ],
        },
        holes: Vec::new(),
    };
    let plan = SupportPlanIR {
        schema_version: CURRENT_SUPPORT_PLAN_IR_SCHEMA_VERSION,
        entries: vec![
            // The fixture pins every plan-entry field, so the emitted document
            // shape is fully determined by this literal.
            // exhaustive: fixture pins every field
            slicer_ir::SupportPlanEntry {
                global_layer_index: 0,
                object_id: "obj-0".to_owned(),
                region_id: 0,
                family_id: "tree".to_owned(),
                demand_ids: Vec::new(),
                body_ids: Vec::new(),
                anchor_layer_index: 0,
                anchor_z: 0,
                roles: vec![
                    SupportPlanRoleRegion {
                        role: SupportPlanRole::SupportBody,
                        regions: vec![square(5.0)],
                    },
                    SupportPlanRoleRegion {
                        role: SupportPlanRole::TopInterface,
                        regions: vec![square(6.0)],
                    },
                    SupportPlanRoleRegion {
                        role: SupportPlanRole::BaseInterface,
                        regions: vec![square(7.0)],
                    },
                    SupportPlanRoleRegion {
                        role: SupportPlanRole::BottomInterface,
                        regions: vec![square(8.0)],
                    },
                ],
                skeleton: None,
                capabilities: Vec::new(),
                provenance: Vec::new(),
                decline_reason: None,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
            // Raft prefix entries carry no geometry and must be skipped.
            // exhaustive: fixture pins every field (skipped sentinel entry)
            slicer_ir::SupportPlanEntry {
                global_layer_index: -1,
                object_id: "obj-0".to_owned(),
                region_id: 0,
                family_id: "tree".to_owned(),
                demand_ids: Vec::new(),
                body_ids: Vec::new(),
                anchor_layer_index: 0,
                anchor_z: 0,
                roles: vec![SupportPlanRoleRegion {
                    role: SupportPlanRole::TopInterface,
                    regions: vec![square(9.0)],
                }],
                skeleton: None,
                capabilities: Vec::new(),
                provenance: Vec::new(),
                decline_reason: None,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
        ],
        raft_plan: None,
    };

    let doc = build_preview_doc(&geometry, &plan, &global_layers);
    assert_eq!(doc.schema_version, "1.2.0");
    let layer_0 = doc
        .layers
        .iter()
        .find(|layer| layer.layer_index == 0)
        .expect("layer 0 must exist");
    assert_eq!(
        layer_0.support_body.len(),
        1,
        "body regions stay in support_body"
    );
    assert_eq!(
        layer_0.support_interface.len(),
        3,
        "all three interface roles merge into support_interface"
    );
    let mut contours: Vec<_> = layer_0
        .support_interface
        .iter()
        .map(|polygon| polygon.contour[0][0])
        .collect();
    contours.sort_by(f64::total_cmp);
    assert_eq!(contours, vec![6.0, 7.0, 8.0]);
    assert!(
        doc.layers
            .iter()
            .all(|layer| layer.layer_index != 1 || layer.support_interface.is_empty()),
        "layer 1 has no plan entry and must carry no support_interface"
    );
}

#[test]
fn no_gcode_side_effects_exit_zero() {
    let tmp = TempDir::new().expect("tempdir");
    let output = tmp.path().join("support-preview.json");
    let config = write_config(&tmp, true);
    let before = snapshot_tree(tmp.path());

    let result = run_support_preview(
        &fixture_path(),
        &output,
        Some(&config),
        &[module_dir()],
        true,
    );
    assert!(
        result.is_ok(),
        "support preview should return Ok: {result:?}"
    );

    let after = snapshot_tree(tmp.path());
    let created: Vec<_> = after.difference(&before).cloned().collect();
    assert_eq!(created, vec![PathBuf::from("support-preview.json")]);
    assert!(output.exists(), "JSON output must exist");
    assert!(
        !after.iter().any(|path| path
            .extension()
            .is_some_and(|extension| extension == "gcode")),
        "support preview must not create G-code"
    );
}

#[test]
fn intermediate_sentinel_entries_skipped_and_counted() {
    let mut entries = HashMap::new();
    for layer_index in 0..3 {
        entries.insert(
            SupportGeometryKey {
                global_support_layer_index: layer_index,
                object_id: format!("real-{layer_index}"),
                region_id: 0,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
            vec![unit_square()],
        );
    }
    for sentinel_index in 0..2 {
        entries.insert(
            SupportGeometryKey {
                global_support_layer_index: u32::MAX,
                object_id: format!("sentinel-{sentinel_index}"),
                region_id: 0,
                // chain-empty fixture source: unpainted region
                variant_chain: Vec::new(),
            },
            vec![unit_square()],
        );
    }
    let geometry = SupportGeometryIR {
        schema_version: CURRENT_SUPPORT_GEOMETRY_IR_SCHEMA_VERSION,
        support_layer_height_mm: 0.2,
        support_top_z_distance: 0.1,
        entries,
    };
    let global_layers: Vec<_> = (0..3)
        .map(|index| GlobalLayer {
            index,
            z: 0.2 * (index + 1) as f32,
            ..GlobalLayer::default()
        })
        .collect();

    let doc = build_preview_doc(&geometry, &SupportPlanIR::default(), &global_layers);
    assert_eq!(doc.skipped_intermediate_entries, 2);
    assert_eq!(doc.layer_count, 3);
    assert_eq!(doc.layers.len(), 3);
    assert_eq!(
        doc.layers
            .iter()
            .map(|layer| layer.layer_index)
            .collect::<Vec<_>>(),
        vec![0, 1, 2]
    );
    assert!(
        doc.layers.iter().all(|layer| layer.support_body.is_empty()),
        "an empty plan must yield no support_body regions"
    );
}

#[test]
fn support_disabled_yields_empty_layers_exit_zero() {
    let tmp = TempDir::new().expect("tempdir");
    let output = tmp.path().join("support-preview.json");
    let config = write_config(&tmp, false);

    if let Err(error) = run_support_preview(
        &fixture_path(),
        &output,
        Some(&config),
        &[module_dir()],
        true,
    ) {
        panic!("support preview failed: {error}");
    }
    let doc = read_doc(&output);
    assert_eq!(doc["schema_version"], "1.2.0");
    assert_eq!(doc["layer_count"], FIXTURE_LAYER_COUNT);
    let planned = prepared_context(false);
    assert_eq!(
        planned.plan.global_layers.len() as u64,
        FIXTURE_LAYER_COUNT,
        "the fixture's planned global layer count must match the emitted layer_count"
    );
    assert_eq!(doc["layers"].as_array().expect("layers").len(), 0);
    assert_eq!(doc["skipped_intermediate_entries"], 0);
}

#[test]
fn sidecar_enables_support_without_config_file() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture_with_sidecar(&tmp, r#"{"enable_support": true}"#);
    let output = tmp.path().join("support-preview.json");

    assert!(run_support_preview(&input, &output, None, &[module_dir()], true).is_ok());
    let doc = read_doc(&output);
    let layers = doc["layers"].as_array().expect("layers must be an array");
    assert!(
        layers.iter().any(|layer| {
            layer["support"]
                .as_array()
                .is_some_and(|support| !support.is_empty())
        }),
        "the sidecar must enable supports without a --config file"
    );
}

#[test]
fn sidecar_disables_support_without_config_file() {
    let tmp = TempDir::new().expect("tempdir");
    let input = write_fixture_with_sidecar(&tmp, r#"{"enable_support": false}"#);
    let output = tmp.path().join("support-preview.json");

    assert!(run_support_preview(&input, &output, None, &[module_dir()], true).is_ok());
    let doc = read_doc(&output);
    assert_eq!(doc["layer_count"], FIXTURE_LAYER_COUNT);
    assert_eq!(doc["layers"].as_array().expect("layers").len(), 0);
}

#[test]
fn explicit_config_file_wins_over_sidecar() {
    let tmp = TempDir::new().expect("tempdir");
    // The sidecar says enabled, the explicit --config file says disabled:
    // the file must win, mirroring the slice path's seeding order.
    let input = write_fixture_with_sidecar(&tmp, r#"{"enable_support": true}"#);
    let config = write_config(&tmp, false);
    let output = tmp.path().join("support-preview.json");

    assert!(run_support_preview(&input, &output, Some(&config), &[module_dir()], true).is_ok());
    let doc = read_doc(&output);
    assert_eq!(doc["layers"].as_array().expect("layers").len(), 0);
}

#[test]
fn missing_input_errors_without_output() {
    let tmp = TempDir::new().expect("tempdir");
    let input = tmp.path().join("does-not-exist.3mf");
    assert!(
        !input.exists(),
        "the missing-input precondition must hold: {}",
        input.display()
    );
    let output = tmp.path().join("support-preview.json");

    let result = run_support_preview(&input, &output, None, &[module_dir()], true);
    assert!(result.is_err(), "missing input must return an error");
    assert!(
        !output.exists(),
        "missing input must not create JSON output"
    );
    assert!(
        !output.with_extension("tmp").exists(),
        "missing input must not leak temporary output"
    );
}
