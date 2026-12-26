//! AC-9: model-io retains the build-item Z rotation under canonical's producer
//! rule (`_BBS_3MF_Importer::_create_object_instance`,
//! `_BBS_3MF_Importer::_handle_end_metadata`, `_is_published_3mf`).

use std::io::{Cursor, Write};

use slicer_model_io::load_model;
use tempfile::NamedTempFile;

/// Row-major 3MF item transform mapping the X axis to `(cos θ, sin θ)`.
fn rotation_transform_deg(theta_deg: f64) -> String {
    let (s, c) = theta_deg.to_radians().sin_cos();
    format!("{c} {s} 0 {} {c} 0 0 0 1 0 0 0", -s)
}

fn write_3mf(model_xml: &str) -> NamedTempFile {
    let mut zip_bytes = Vec::new();
    let cursor = Cursor::new(&mut zip_bytes);
    let mut zip_writer = zip::ZipWriter::new(cursor);
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    zip_writer.start_file("3D/3dmodel.model", options).unwrap();
    zip_writer.write_all(model_xml.as_bytes()).unwrap();
    zip_writer.finish().unwrap();

    let mut file = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
    file.write_all(&zip_bytes).unwrap();
    file.flush().unwrap();
    file
}

fn metadata_xml(entries: &[(&str, &str)]) -> String {
    entries
        .iter()
        .map(|(name, value)| format!("  <metadata name=\"{name}\">{value}</metadata>\n"))
        .collect()
}

fn simple_3mf(metadata: &[(&str, &str)], item_transform: Option<&str>) -> NamedTempFile {
    let item = match item_transform {
        Some(transform) => format!("<item objectid=\"1\" transform=\"{transform}\" />"),
        None => "<item objectid=\"1\" />".to_owned(),
    };
    let model_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
{}
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="1" y="0" z="0" />
          <vertex x="0" y="1" z="0" />
          <vertex x="0" y="0" z="1" />
        </vertices>
        <triangles>
          <triangle v1="0" v2="1" v3="2" />
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    {item}
  </build>
</model>"#,
        metadata_xml(metadata)
    );
    write_3mf(&model_xml)
}

/// A 3MF whose object 1 has no mesh but a component pointing at mesh object 2
/// with a 45° component transform; the build item itself is the identity.
fn component_rotated_3mf(metadata: &[(&str, &str)]) -> NamedTempFile {
    let component_transform = rotation_transform_deg(45.0);
    let model_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
{}
  <resources>
    <object id="1" type="model">
      <components>
        <component objectid="2" transform="{component_transform}" />
      </components>
    </object>
    <object id="2" type="model">
      <mesh>
        <vertices>
          <vertex x="1" y="0" z="0" />
          <vertex x="0" y="1" z="0" />
          <vertex x="0" y="0" z="1" />
        </vertices>
        <triangles>
          <triangle v1="0" v2="1" v3="2" />
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="1" />
  </build>
</model>"#,
        metadata_xml(metadata)
    );
    write_3mf(&model_xml)
}

fn assert_baked_vertex(vertices: &[slicer_ir::Point3], expected: (f32, f32, f32)) {
    assert!(
        vertices.iter().any(|vertex| {
            (vertex.x - expected.0).abs() <= 1e-4
                && (vertex.y - expected.1).abs() <= 1e-4
                && (vertex.z - expected.2).abs() <= 1e-4
        }),
        "baked vertex {expected:?} not found in {vertices:?}"
    );
}

fn assert_identity(matrix: &[f64; 16]) {
    let expected = [
        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
    ];
    for (actual, expected) in matrix.iter().zip(expected) {
        assert!(
            (actual - expected).abs() <= 1e-4,
            "transform is not identity: {matrix:?}"
        );
    }
}

#[test]
fn ac9_orca_application_tag_records_rotation() {
    let file = simple_3mf(
        &[("Application", "OrcaSlicer-2.3.0")],
        Some(&rotation_transform_deg(30.0)),
    );
    let mesh_ir = load_model(file.path()).unwrap();
    let object = &mesh_ir.objects[0];
    assert!((object.model_rotation_z_deg - 30.0).abs() <= 1e-6);
    let (s, c) = 30.0_f32.to_radians().sin_cos();
    assert_baked_vertex(&object.mesh.vertices, (c, s, 0.0));
    assert_identity(&object.transform.matrix);
}

#[test]
fn ac9_negative_rotation_is_not_normalised() {
    let file = simple_3mf(
        &[("Application", "OrcaSlicer-2.3.0")],
        Some(&rotation_transform_deg(-30.0)),
    );
    let object = &load_model(file.path()).unwrap().objects[0];
    assert!((object.model_rotation_z_deg - (-30.0)).abs() <= 1e-6);
    assert_identity(&object.transform.matrix);
}

#[test]
fn ac9_mirrored_item_gives_180_degrees() {
    let file = simple_3mf(
        &[("Application", "OrcaSlicer-2.3.0")],
        Some("-1 0 0 0 1 0 0 0 1 0 0 0"),
    );
    let object = &load_model(file.path()).unwrap().objects[0];
    assert!((object.model_rotation_z_deg - 180.0).abs() <= 1e-6);
    assert_baked_vertex(&object.mesh.vertices, (-1.0, 0.0, 0.0));
    assert_identity(&object.transform.matrix);
}

#[test]
fn ac9_bambu_application_tag_records_rotation() {
    let file = simple_3mf(
        &[("Application", "BambuStudio-01.10.00.00")],
        Some(&rotation_transform_deg(30.0)),
    );
    let object = &load_model(file.path()).unwrap().objects[0];
    assert!((object.model_rotation_z_deg - 30.0).abs() <= 1e-6);
    assert_identity(&object.transform.matrix);
}

#[test]
fn ac9_orca_slicer_version_metadata_marks_producer() {
    let file = simple_3mf(
        &[("OrcaSlicer", "2.3.2")],
        Some(&rotation_transform_deg(30.0)),
    );
    let object = &load_model(file.path()).unwrap().objects[0];
    assert!((object.model_rotation_z_deg - 30.0).abs() <= 1e-6);
}

#[test]
fn ac9_orca_published_flag_marks_producer() {
    let file = simple_3mf(
        &[("orca_published", "1")],
        Some(&rotation_transform_deg(30.0)),
    );
    let object = &load_model(file.path()).unwrap().objects[0];
    assert!((object.model_rotation_z_deg - 30.0).abs() <= 1e-6);
}

#[test]
fn ac9_third_party_3mf_bakes_and_records_zero() {
    let file = simple_3mf(&[], Some(&rotation_transform_deg(30.0)));
    let object = &load_model(file.path()).unwrap().objects[0];
    assert_eq!(object.model_rotation_z_deg, 0.0);
    let (s, c) = 30.0_f32.to_radians().sin_cos();
    assert_baked_vertex(&object.mesh.vertices, (c, s, 0.0));
    assert_identity(&object.transform.matrix);
}

#[test]
fn ac9_component_transform_is_not_the_print_object_rotation() {
    let file = component_rotated_3mf(&[("Application", "OrcaSlicer-2.3.0")]);
    let object = &load_model(file.path()).unwrap().objects[0];
    assert_eq!(
        object.model_rotation_z_deg, 0.0,
        "component transforms are volume transforms, not the print-object trafo"
    );
    let (s, c) = 45.0_f32.to_radians().sin_cos();
    assert_baked_vertex(&object.mesh.vertices, (c, s, 0.0));
    assert_identity(&object.transform.matrix);
}

#[test]
fn ac9_stl_records_zero() {
    let stl = "solid t\nfacet normal 0 0 1\n outer loop\n  vertex 0 0 0\n  vertex 1 0 0\n  vertex 0 1 0\n endloop\nendfacet\nendsolid t\n";
    let mut file = tempfile::Builder::new().suffix(".stl").tempfile().unwrap();
    file.write_all(stl.as_bytes()).unwrap();
    file.flush().unwrap();
    let mesh_ir = load_model(file.path()).unwrap();
    assert_eq!(mesh_ir.objects[0].model_rotation_z_deg, 0.0);
}
