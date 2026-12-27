//! In-memory 3MF importer and pure normalization-hook contracts.

use std::io::Write as _;

use slicer_ir::ConfigValue;
use slicer_model_io::{
    load_3mf_from_bytes_with_normalizer, load_model, load_model_from_bytes,
    read_3mf_layer_config_ranges_from_bytes_with_normalizer,
    read_3mf_plate_metadata_from_bytes_with_normalizer, read_3mf_project_settings_from_bytes,
    read_3mf_project_settings_from_bytes_with_normalizer, ImportNormalization, ModelLoadOptions,
};

struct TestNormalization;

impl ImportNormalization for TestNormalization {
    fn normalize_key(&self, key: &str) -> String {
        match key {
            "orca_alias" => "layer_height".to_string(),
            "spiral_mode" => "spiral_vase".to_string(),
            other => other.to_string(),
        }
    }

    fn normalize_value(&self, key: &str, value: &str) -> String {
        match (key, value) {
            ("seam_position", "back") => "rear".to_string(),
            ("wall_generator", "classic") => "Classic".to_string(),
            _ => value.to_string(),
        }
    }
}

fn archive_bytes() -> Vec<u8> {
    let model = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <metadata name="Application">OrcaSlicer-2.3.0</metadata>
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0"/>
          <vertex x="1" y="0" z="0"/>
          <vertex x="0" y="1" z="0"/>
          <vertex x="0" y="0" z="1"/>
        </vertices>
        <triangles>
          <triangle v1="0" v2="2" v3="1"/>
          <triangle v1="0" v2="1" v3="3"/>
          <triangle v1="0" v2="3" v3="2"/>
          <triangle v1="1" v2="2" v3="3"/>
        </triangles>
      </mesh>
    </object>
  </resources>
  <build><item objectid="1"/></build>
</model>"#;
    let sidecar = r#"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <object id="1">
    <metadata key="orca_alias" value="0.25"/>
    <metadata key="seam_position" value="back"/>
  </object>
  <plate><metadata key="spiral_mode" value="1"/></plate>
</config>"#;
    let ranges = r#"<?xml version="1.0" encoding="UTF-8"?>
<objects>
  <object id="1">
    <range min_z="0.2" max_z="0.4">
      <option opt_key="orca_alias">0.3</option>
      <option opt_key="seam_position">back</option>
    </range>
  </object>
</objects>"#;

    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(cursor);
    let options = zip::write::SimpleFileOptions::default();
    for (name, contents) in [
        ("3D/3dmodel.model", model),
        ("Metadata/model_settings.config", sidecar),
        (
            "Metadata/project_settings.config",
            r#"{"spiral_mode":"1","wall_generator":"classic"}"#,
        ),
        ("Metadata/layer_config_ranges.xml", ranges),
    ] {
        writer.start_file(name, options).expect("zip entry starts");
        writer
            .write_all(contents.as_bytes())
            .expect("zip entry writes");
    }
    writer.finish().expect("zip finishes").into_inner()
}

#[test]
fn byte_loader_matches_path_loader_and_applies_hook_before_config_conversion() {
    let bytes = archive_bytes();
    let temp = tempfile::tempdir().expect("tempdir");
    let path = temp.path().join("fixture.3mf");
    std::fs::write(&path, &bytes).expect("fixture writes");

    let from_path = load_model(&path).expect("path load succeeds");
    let from_bytes = load_model_from_bytes(&bytes, "fixture.3mf").expect("byte load succeeds");
    assert_eq!(from_bytes, from_path);
    assert!(slicer_model_io::is_orca_3mf(&path));
    assert!(slicer_model_io::is_orca_3mf_from_bytes(&bytes));

    let normalized = load_3mf_from_bytes_with_normalizer(
        &bytes,
        "fixture.3mf",
        &ModelLoadOptions::default(),
        &TestNormalization,
    )
    .expect("normalized byte load succeeds");
    let config = &normalized.objects[0].config.data;
    assert_eq!(
        config.get("layer_height"),
        Some(&ConfigValue::String("0.25".to_string()))
    );
    assert_eq!(
        config.get("seam_position"),
        Some(&ConfigValue::String("rear".to_string()))
    );
    assert!(!config.contains_key("orca_alias"));
}

#[test]
fn byte_sidecar_entrypoints_share_the_same_pure_hook() {
    let bytes = archive_bytes();
    assert!(slicer_model_io::is_project_3mf_from_bytes(&bytes));
    assert!(slicer_model_io::is_orca_3mf_from_bytes(&bytes));

    let identity = read_3mf_project_settings_from_bytes(&bytes).expect("project settings present");
    assert!(identity.contains_key("spiral_mode"));
    let settings = read_3mf_project_settings_from_bytes_with_normalizer(&bytes, &TestNormalization)
        .expect("normalized project settings present");
    assert_eq!(
        settings.get("spiral_vase"),
        Some(&ConfigValue::String("1".to_string()))
    );
    assert_eq!(
        settings.get("wall_generator"),
        Some(&ConfigValue::String("Classic".to_string()))
    );

    let plate = read_3mf_plate_metadata_from_bytes_with_normalizer(&bytes, &TestNormalization)
        .expect("plate metadata present");
    assert_eq!(plate.get("spiral_vase").map(String::as_str), Some("1"));

    let ranges =
        read_3mf_layer_config_ranges_from_bytes_with_normalizer(&bytes, &TestNormalization)
            .expect("layer ranges present");
    assert_eq!(ranges.len(), 1);
    assert_eq!(
        ranges[0].values.get("layer_height").map(String::as_str),
        Some("0.3")
    );
    assert_eq!(
        ranges[0].values.get("seam_position").map(String::as_str),
        Some("rear")
    );
}

#[test]
fn bambu_project_detection_does_not_select_orca_normalization() {
    let model = r#"<model unit="millimeter">
  <metadata name="Application">BambuStudio-2.0.0</metadata>
  <resources/>
</model>"#;
    let cursor = std::io::Cursor::new(Vec::new());
    let mut writer = zip::ZipWriter::new(cursor);
    writer
        .start_file("3D/3dmodel.model", zip::write::SimpleFileOptions::default())
        .expect("model entry starts");
    writer.write_all(model.as_bytes()).expect("model writes");
    let bytes = writer.finish().expect("zip finishes").into_inner();

    assert!(slicer_model_io::is_project_3mf_from_bytes(&bytes));
    assert!(!slicer_model_io::is_orca_3mf_from_bytes(&bytes));
}
