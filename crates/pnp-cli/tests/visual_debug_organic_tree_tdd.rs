//! Packet support-generation-remediation_07 — visual-debug acceptance tests
//! (AC-8) for the canonical organic tree engine on `SupportTest.stl`.

use std::fs;
use std::path::{Path, PathBuf};

use pnp_cli::visual_debug::{
    run_visual_debug, FrameMode, LayerSelector, TapSelector, VisualDebugRequest, VisualDebugSource,
    VisualizationSpec,
};
use serde_json::{json, Value};
use tempfile::TempDir;

const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/pnp-cli has parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

fn support_test_model() -> PathBuf {
    workspace_root().join("crates/slicer-runtime/tests/fixtures/support-family/SupportTest.stl")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules/core-modules")
}

fn write_organic_support_config(dir: &Path) -> PathBuf {
    fs::create_dir_all(dir).expect("create config directory");
    let path = dir.join("organic-support.json");
    let config = json!({
        "layer_height": 0.2,
        "initial_layer_print_height": 0.2,
        "line_width": 0.4,
        "nozzle_diameter": 0.4,
        "filament_diameter": 1.75,
        "sparse_infill_density": 20.0,
        "wall_loops": 2,
        "enable_support": true,
        "support_type": "tree(auto)",
        "support_style": "organic",
        "support_threshold_angle": 30.0,
        "support_object_xy_distance": 0.35,
        "support_top_z_distance": 0.2,
        "support_layer_height_mm": 0.0,
        "support_interface_spacing": 0.4,
        "support_interface_top_layers": 2,
        "support_interface_bottom_layers": 2,
        "support_on_build_plate_only": true,
        "tree_support_branch_angle_organic": 40.0,
        "tree_support_branch_diameter_organic": 2.0,
        "tree_support_branch_distance_organic": 1.0,
        "tree_support_top_rate": 30.0,
        "tree_support_tip_diameter": 0.8,
        "tree_support_wall_count": 1
    });
    fs::write(
        &path,
        serde_json::to_vec_pretty(&config).expect("serialize config"),
    )
    .expect("write organic config");
    path
}

fn build_request(
    schema_version: &str,
    config: PathBuf,
    layers: Vec<LayerSelector>,
    taps: Vec<&str>,
    visualizations: Vec<VisualizationSpec>,
) -> VisualDebugRequest {
    // exhaustive: model-source organic tree visual-debug fixture; VisualDebugRequest has no Default
    VisualDebugRequest {
        schema_version: schema_version.into(),
        source: VisualDebugSource::Model {
            model: Some(support_test_model()),
            config: Some(config),
            module_dirs: vec![core_modules_dir()],
            path: None,
        },
        layers,
        taps: taps
            .into_iter()
            .map(|name| TapSelector::Name(name.into()))
            .collect(),
        visualizations,
        resolution_scale: 1,
        gcode_line_width_mm: None,
        frame: FrameMode::Model,
    }
}

fn read_manifest(manifest_path: &Path) -> Value {
    serde_json::from_slice(&fs::read(manifest_path).expect("read manifest.json"))
        .expect("parse manifest.json")
}

fn read_valid_png(bundle_dir: &Path, relative_path: &str) -> Vec<u8> {
    let full = bundle_dir.join(relative_path);
    assert!(full.is_file(), "expected PNG on disk at {}", full.display());
    let bytes = fs::read(&full).expect("read rendered PNG");
    assert!(
        bytes.len() > PNG_MAGIC.len() && &bytes[..PNG_MAGIC.len()] == PNG_MAGIC,
        "expected non-empty valid PNG at {} ({} bytes)",
        full.display(),
        bytes.len()
    );
    bytes
}

#[test]
fn organic_tree_layer_geometry_and_determinism() {
    let tmp = TempDir::new().expect("tempdir");
    let config = write_organic_support_config(tmp.path());

    // 1. Render per-layer filled_areas + filament_lines for Layer::Support and Layer::PathOptimization.
    let out_a = tmp.path().join("bundle_layers_a");
    let sample_layers = [0_i64, 30, 60, 100, 122, 123];
    let layer_selectors: Vec<LayerSelector> = sample_layers
        .iter()
        .copied()
        .map(LayerSelector::Index)
        .collect();
    let layer_vizs = vec![
        VisualizationSpec::Name("filled_areas".into()),
        VisualizationSpec::Name("filament_lines".into()),
    ];

    let req_a = build_request(
        "1.1.0",
        config.clone(),
        layer_selectors,
        vec!["Layer::Support", "Layer::PathOptimization"],
        layer_vizs.clone(),
    );
    let manifest_a = read_manifest(
        &run_visual_debug(req_a, &out_a, false)
            .expect("visual-debug 1.1.0 layer bundle should succeed"),
    );

    let images_a = manifest_a["images"].as_array().expect("images array");
    assert_eq!(
        images_a.len(),
        2 * sample_layers.len() * 2,
        "expected 2 taps * {} layers * 2 visualizations entries, got {}",
        sample_layers.len(),
        images_a.len()
    );
    for entry in images_a {
        let rel = entry["png_path"].as_str().expect("png_path string");
        read_valid_png(&out_a, rel);
        let warnings = entry["warnings"].as_array().expect("warnings array");
        assert!(
            warnings.is_empty(),
            "unexpected render warning: {warnings:#?}"
        );
    }

    // Verify Layer::Support emits SupportBody paths from the build plate (l0) through mid layer 60,
    // and TopInterface paths at layer 123.
    let base_support = images_a
        .iter()
        .find(|e| e["tap"] == "Layer::Support" && e["layer_index"] == 0)
        .expect("Layer::Support l0");
    let base_entries = base_support["typed_capture"]["value"]["entries"]
        .as_array()
        .expect("Layer::Support l0 entries");
    assert!(
        base_entries.iter().any(|entry| {
            entry["role"] == "SupportBody" && !entry["paths"].as_array().is_some_and(Vec::is_empty)
        }),
        "expected non-empty build-plate SupportBody paths at Layer::Support l0: {base_entries:#?}"
    );
    let trunk_support = images_a
        .iter()
        .find(|e| e["tap"] == "Layer::Support" && e["layer_index"] == 60)
        .expect("Layer::Support l60");
    let trunk_entries = trunk_support["typed_capture"]["value"]["entries"]
        .as_array()
        .expect("Layer::Support l60 entries");
    assert!(
        trunk_entries.iter().any(|entry| {
            entry["role"] == "SupportBody" && !entry["paths"].as_array().is_some_and(Vec::is_empty)
        }),
        "expected non-empty SupportBody paths at Layer::Support l60: {trunk_entries:#?}"
    );
    let top_interface = images_a
        .iter()
        .find(|e| e["tap"] == "Layer::Support" && e["layer_index"] == 123)
        .expect("Layer::Support l123");
    let top_entries = top_interface["typed_capture"]["value"]["entries"]
        .as_array()
        .expect("Layer::Support l123 entries");
    assert!(
        top_entries.iter().any(|entry| {
            entry["role"] == "TopInterface" && !entry["paths"].as_array().is_some_and(Vec::is_empty)
        }),
        "expected non-empty TopInterface paths at Layer::Support l123: {top_entries:#?}"
    );

    // Verify Layer::PathOptimization includes model walls + SupportMaterial at l0 and l60,
    // and SupportInterface at l123.
    for layer_idx in [0_i64, 60] {
        let layer_entry = images_a
            .iter()
            .find(|e| e["tap"] == "Layer::PathOptimization" && e["layer_index"] == layer_idx)
            .unwrap_or_else(|| panic!("Layer::PathOptimization l{layer_idx}"));
        let entities = layer_entry["typed_capture"]["value"]["ordered_entities"]
            .as_array()
            .unwrap_or_else(|| panic!("ordered_entities l{layer_idx}"));
        assert!(
            entities.iter().any(|e| e["role"] == "SupportMaterial"),
            "expected SupportMaterial entity at Layer::PathOptimization l{layer_idx}"
        );
        assert!(
            entities.iter().any(|e| e["role"] == "OuterWall"),
            "expected OuterWall entity at Layer::PathOptimization l{layer_idx}"
        );
    }

    let final_layer_123 = images_a
        .iter()
        .find(|e| e["tap"] == "Layer::PathOptimization" && e["layer_index"] == 123)
        .expect("Layer::PathOptimization l123");
    let entities_123 = final_layer_123["typed_capture"]["value"]["ordered_entities"]
        .as_array()
        .expect("ordered_entities l123");
    assert!(
        entities_123.iter().any(|e| e["role"] == "SupportInterface"),
        "expected SupportInterface entity at Layer::PathOptimization l123"
    );

    // 2. Render PrePass::SupportGeometry under filament_lines (its skeleton centerlines carry width=0.0
    // so visual_debug_render renders them under filament_lines and silhouette rather than filled_areas).
    let out_prepass = tmp.path().join("bundle_prepass");
    let prepass_layers = [0_i64, 60, 123];
    let req_prepass = build_request(
        "1.1.0",
        config.clone(),
        prepass_layers
            .iter()
            .copied()
            .map(LayerSelector::Index)
            .collect(),
        vec!["PrePass::SupportGeometry"],
        vec![VisualizationSpec::Name("filament_lines".into())],
    );
    let manifest_prepass = read_manifest(
        &run_visual_debug(req_prepass, &out_prepass, false)
            .expect("PrePass::SupportGeometry filament_lines should succeed"),
    );
    let prepass_images = manifest_prepass["images"]
        .as_array()
        .expect("prepass images");
    assert_eq!(prepass_images.len(), prepass_layers.len());
    let mut prepass_pngs: Vec<Vec<u8>> = Vec::with_capacity(prepass_layers.len());
    for (entry, expected_layer) in prepass_images.iter().zip(prepass_layers.iter()) {
        assert_eq!(entry["tap"], "PrePass::SupportGeometry");
        assert_eq!(entry["layer_index"], *expected_layer);
        assert_eq!(entry["ir_schema_version"], "2.0.0");
        assert!(
            entry["warnings"].as_array().is_some_and(Vec::is_empty),
            "unexpected PrePass::SupportGeometry warning: {entry:#?}"
        );
        prepass_pngs.push(read_valid_png(
            &out_prepass,
            entry["png_path"].as_str().expect("prepass png_path"),
        ));
    }
    assert_ne!(
        prepass_pngs[0], prepass_pngs[1],
        "build plate (l0) and mid trunk (l60) PrePass::SupportGeometry PNGs must differ"
    );
    assert_ne!(
        prepass_pngs[1], prepass_pngs[2],
        "mid trunk (l60) and interface (l123) PrePass::SupportGeometry PNGs must differ"
    );

    // 3. Verify byte-for-byte deterministic PNG output on repeated runs.
    let out_b = tmp.path().join("bundle_layers_b");
    let req_b = build_request(
        "1.1.0",
        config,
        vec![
            LayerSelector::Index(0),
            LayerSelector::Index(60),
            LayerSelector::Index(123),
        ],
        vec!["Layer::Support", "Layer::PathOptimization"],
        layer_vizs,
    );
    let manifest_b = read_manifest(
        &run_visual_debug(req_b, &out_b, false)
            .expect("determinism visual-debug run should succeed"),
    );
    for entry_b in manifest_b["images"].as_array().expect("images_b") {
        let rel = entry_b["png_path"].as_str().expect("png_path_b");
        let bytes_b = read_valid_png(&out_b, rel);
        let bytes_a = read_valid_png(&out_a, rel);
        assert_eq!(
            bytes_a, bytes_b,
            "PNG mismatch across identical runs for {rel}"
        );
    }
}

#[test]
fn organic_tree_gcode_emit_filament_lines_and_silhouette() {
    let tmp = TempDir::new().expect("tempdir");
    let config = write_organic_support_config(tmp.path());

    // 1.1.0 PostPass::GCodeEmit filament_lines capture + typed command verification.
    let out_gcode = tmp.path().join("gcode_lines");
    let req_gcode = build_request(
        "1.1.0",
        config.clone(),
        vec![LayerSelector::Index(60)],
        vec!["PostPass::GCodeEmit"],
        vec![VisualizationSpec::Name("filament_lines".into())],
    );
    let m_gcode = read_manifest(
        &run_visual_debug(req_gcode, &out_gcode, false)
            .expect("PostPass::GCodeEmit filament_lines should succeed"),
    );
    let gcode_images = m_gcode["images"].as_array().expect("gcode images");
    assert_eq!(gcode_images.len(), 1);
    read_valid_png(
        &out_gcode,
        gcode_images[0]["png_path"].as_str().expect("png_path"),
    );
    let commands = gcode_images[0]["typed_capture"]["value"]["commands"]
        .as_array()
        .expect("GCodeEmit commands");
    assert!(
        commands.iter().any(|cmd| {
            cmd["Raw"]["text"]
                .as_str()
                .is_some_and(|t| t == ";TYPE:Support")
        }),
        "expected ;TYPE:Support comment marker in PostPass::GCodeEmit"
    );
    assert!(
        commands.iter().any(|cmd| {
            cmd["Raw"]["text"]
                .as_str()
                .is_some_and(|t| t == ";TYPE:Support interface")
        }),
        "expected ;TYPE:Support interface comment marker in PostPass::GCodeEmit"
    );
    assert!(
        commands
            .iter()
            .any(|cmd| cmd["Move"]["role"] == "SupportMaterial"),
        "expected SupportMaterial Move commands in PostPass::GCodeEmit"
    );
    assert!(
        commands
            .iter()
            .any(|cmd| cmd["Move"]["role"] == "SupportInterface"),
        "expected SupportInterface Move commands in PostPass::GCodeEmit"
    );

    // 1.2.0 front silhouette for both PrePass::SupportGeometry and PostPass::GCodeEmit.
    let out_sil = tmp.path().join("silhouette");
    let req_sil = build_request(
        "1.2.0",
        config,
        vec![LayerSelector::Range { start: 0, end: 149 }],
        vec!["PrePass::SupportGeometry", "PostPass::GCodeEmit"],
        vec![VisualizationSpec::Detail {
            kind: "silhouette".into(),
            options: json!({}),
        }],
    );
    let m_sil = read_manifest(
        &run_visual_debug(req_sil, &out_sil, false)
            .expect("1.2.0 silhouette visual-debug bundle should succeed"),
    );
    let sil_images = m_sil["images"].as_array().expect("silhouette images");
    assert_eq!(sil_images.len(), 2);
    for expected_path in [
        "images/PrePass__SupportGeometry_silhouette_front.png",
        "images/PostPass__GCodeEmit_silhouette_front.png",
    ] {
        let entry = sil_images
            .iter()
            .find(|img| img["png_path"] == expected_path)
            .unwrap_or_else(|| panic!("missing silhouette entry {expected_path}: {sil_images:#?}"));
        assert_eq!(entry["view"], "front");
        assert_eq!(entry["layers_rendered"], json!([{"start": 0, "end": 149}]));
        assert!(entry.get("layer_index").is_none());
        assert!(entry.get("layer_z").is_none());
        read_valid_png(&out_sil, expected_path);
    }
}
