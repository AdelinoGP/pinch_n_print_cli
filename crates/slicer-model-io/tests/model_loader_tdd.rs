//! TDD tests for TASK-076: file format loaders (STL/OBJ/3MF).

use std::io::Write;
use std::path::PathBuf;
use tempfile::NamedTempFile;

use slicer_ir::{BoundingBox3, MeshValidationError, PaintSemantic, PaintValue, Point3};
use slicer_model_io::loader::{
    detect_format, load_model, load_model_with_options, ModelFormat, ModelLoadError,
};
use slicer_model_io::{ModelLoadLimits, ModelLoadOptions};

// ---------------------------------------------------------------------------
// Helper: generate a minimal binary STL cube (12 triangles, 8 unique vertices)
// ---------------------------------------------------------------------------
fn write_binary_stl_cube(w: &mut impl Write) {
    // 80-byte header
    w.write_all(&[0u8; 80]).unwrap();
    // triangle count: 12
    w.write_all(&12u32.to_le_bytes()).unwrap();

    // Unit cube vertices for 12 triangles (2 per face, 6 faces)
    let tris: [[[f32; 3]; 3]; 12] = [
        // -Z face (z=0)
        [[0.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0]],
        // +Z face (z=1)
        [[0.0, 0.0, 1.0], [1.0, 0.0, 1.0], [1.0, 1.0, 1.0]],
        [[0.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0]],
        // -X face (x=0)
        [[0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 1.0]],
        [[0.0, 0.0, 0.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0]],
        // +X face (x=1)
        [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0]],
        [[1.0, 0.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]],
        // -Y face (y=0)
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]],
        [[0.0, 0.0, 0.0], [1.0, 0.0, 1.0], [0.0, 0.0, 1.0]],
        // +Y face (y=1)
        [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
        [[0.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]],
    ];

    for tri in &tris {
        // normal (unused, 3 floats)
        w.write_all(&0.0f32.to_le_bytes()).unwrap();
        w.write_all(&0.0f32.to_le_bytes()).unwrap();
        w.write_all(&0.0f32.to_le_bytes()).unwrap();
        // 3 vertices
        for v in tri {
            for c in v {
                w.write_all(&c.to_le_bytes()).unwrap();
            }
        }
        // attribute byte count
        w.write_all(&0u16.to_le_bytes()).unwrap();
    }
}

fn binary_stl_cube_file() -> NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".stl").tempfile().unwrap();
    write_binary_stl_cube(&mut f);
    f.flush().unwrap();
    f
}

fn ascii_stl_cube_file() -> NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".stl").tempfile().unwrap();
    write!(
        f,
        r#"solid cube
  facet normal 0 0 -1
    outer loop
      vertex 0 0 0
      vertex 1 1 0
      vertex 1 0 0
    endloop
  endfacet
  facet normal 0 0 -1
    outer loop
      vertex 0 0 0
      vertex 0 1 0
      vertex 1 1 0
    endloop
  endfacet
  facet normal 0 0 1
    outer loop
      vertex 0 0 1
      vertex 1 0 1
      vertex 1 1 1
    endloop
  endfacet
  facet normal 0 0 1
    outer loop
      vertex 0 0 1
      vertex 1 1 1
      vertex 0 1 1
    endloop
  endfacet
endsolid cube
"#
    )
    .unwrap();
    f.flush().unwrap();
    f
}

fn obj_cube_file() -> NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".obj").tempfile().unwrap();
    write!(
        f,
        r#"# unit cube
v 0.0 0.0 0.0
v 1.0 0.0 0.0
v 1.0 1.0 0.0
v 0.0 1.0 0.0
v 0.0 0.0 1.0
v 1.0 0.0 1.0
v 1.0 1.0 1.0
v 0.0 1.0 1.0
f 1 3 2
f 1 4 3
f 5 6 7
f 5 7 8
f 1 5 8
f 1 8 4
f 2 3 7
f 2 7 6
f 1 2 6
f 1 6 5
f 4 8 7
f 4 7 3
"#
    )
    .unwrap();
    f.flush().unwrap();
    f
}

fn threemf_cube_file() -> NamedTempFile {
    use std::io::Cursor;
    let model_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />
          <vertex x="0" y="0" z="1" />
          <vertex x="1" y="0" z="1" />
          <vertex x="1" y="1" z="1" />
          <vertex x="0" y="1" z="1" />
        </vertices>
        <triangles>
          <triangle v1="0" v2="2" v3="1" />
          <triangle v1="0" v2="3" v3="2" />
          <triangle v1="4" v2="5" v3="6" />
          <triangle v1="4" v2="6" v3="7" />
          <triangle v1="0" v2="4" v3="7" />
          <triangle v1="0" v2="7" v3="3" />
          <triangle v1="1" v2="2" v3="6" />
          <triangle v1="1" v2="6" v3="5" />
          <triangle v1="0" v2="1" v3="5" />
          <triangle v1="0" v2="5" v3="4" />
          <triangle v1="3" v2="7" v3="6" />
          <triangle v1="3" v2="6" v3="2" />
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="1" />
  </build>
</model>"#;

    let mut buf = Vec::new();
    {
        let cursor = Cursor::new(&mut buf);
        let mut zip_writer = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip_writer.start_file("3D/3dmodel.model", options).unwrap();
        zip_writer.write_all(model_xml.as_bytes()).unwrap();
        zip_writer.finish().unwrap();
    }

    let mut f = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();
    f
}

fn threemf_custom_paint_file(vertices_xml: &str, triangle_xml: &str) -> NamedTempFile {
    use std::io::Cursor;
    let model_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
{vertices_xml}
        </vertices>
        <triangles>
{triangle_xml}
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="1" />
  </build>
</model>"#
    );

    let mut buf = Vec::new();
    {
        let cursor = Cursor::new(&mut buf);
        let mut zip_writer = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip_writer.start_file("3D/3dmodel.model", options).unwrap();
        zip_writer.write_all(model_xml.as_bytes()).unwrap();
        zip_writer.finish().unwrap();
    }

    let mut f = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();
    f
}

/// Two-file 3MF whose object XML reaches the loader through a `p:path`
/// sub-model reference instead of inline in `3D/3dmodel.model`: the main model
/// carries an object whose only content is a `<component p:path>` pointing at
/// `3D/Objects/part.model`, and that sub-model file carries the mesh object
/// (id 2) built from `triangle_xml` against a four-vertex table. This is the
/// shape that routes the same triangle XML through `parse_sub_model_objects`
/// rather than `parse_3mf_model_xml`.
fn threemf_submodel_file(triangle_xml: &str) -> NamedTempFile {
    use std::io::Cursor;
    let main_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02" xmlns:p="http://schemas.microsoft.com/3dmanufacturing/production/2015/06">
  <resources>
    <object id="1" type="model">
      <components>
        <component objectid="2" p:path="/3D/Objects/part.model" />
      </components>
    </object>
  </resources>
  <build>
    <item objectid="1" />
  </build>
</model>"#;
    let sub_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="2" type="model">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />
        </vertices>
        <triangles>
{triangle_xml}
        </triangles>
      </mesh>
    </object>
  </resources>
</model>"#
    );

    let mut buf = Vec::new();
    {
        let cursor = Cursor::new(&mut buf);
        let mut zip_writer = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip_writer.start_file("3D/3dmodel.model", options).unwrap();
        zip_writer.write_all(main_xml.as_bytes()).unwrap();
        zip_writer
            .start_file("3D/Objects/part.model", options)
            .unwrap();
        zip_writer.write_all(sub_xml.as_bytes()).unwrap();
        zip_writer.finish().unwrap();
    }

    let mut f = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();
    f
}

// ---------------------------------------------------------------------------
// Hostile-fixture helpers (packet 07, step 7: the validator gate)
// ---------------------------------------------------------------------------

/// Binary STL whose single triangle carries a NaN y coordinate on its third
/// vertex. stl_io parses the NaN bit pattern without complaint, so only the
/// mesh validator can reject it.
fn binary_stl_nan_vertex_file() -> NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".stl").tempfile().unwrap();
    // 80-byte header
    f.write_all(&[0u8; 80]).unwrap();
    // triangle count: 1
    f.write_all(&1u32.to_le_bytes()).unwrap();
    // normal (unused, 3 floats)
    for _ in 0..3 {
        f.write_all(&0.0f32.to_le_bytes()).unwrap();
    }
    // vertices: (0,0,0), (1,0,0), (0,NaN,0)
    for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, f32::NAN, 0.0]] {
        for c in v {
            f.write_all(&c.to_le_bytes()).unwrap();
        }
    }
    // attribute byte count
    f.write_all(&0u16.to_le_bytes()).unwrap();
    f.flush().unwrap();
    f
}

/// OBJ whose third vertex is NaN and is referenced by the only face. tobj's
/// `single_index` mode emits only face-referenced vertices, so an unreferenced
/// NaN vertex would be dropped and the load would succeed — the face reference
/// is load-bearing.
fn obj_nan_vertex_file() -> NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".obj").tempfile().unwrap();
    write!(
        f,
        r#"v 0.0 0.0 0.0
v 1.0 0.0 0.0
v NaN 0.0 0.0
f 1 2 3
"#
    )
    .unwrap();
    f.flush().unwrap();
    f
}

// ---------------------------------------------------------------------------
// Byte-limit fixtures (packet 07, step 8: capped ZIP member reads)
// ---------------------------------------------------------------------------

/// Minimal valid model XML (one object, one triangle, one build item), written
/// as single-line `concat!` pieces so its byte length is independent of the
/// source file's line endings. Base for the size-padded 3MF fixtures.
const MINIMAL_MODEL_XML: &str = concat!(
    r#"<?xml version="1.0"?>"#,
    r#"<model unit="millimeter">"#,
    r#"<resources>"#,
    r#"<object id="1" type="model">"#,
    r#"<mesh>"#,
    r#"<vertices>"#,
    r#"<vertex x="0" y="0" z="0"/>"#,
    r#"<vertex x="1" y="0" z="0"/>"#,
    r#"<vertex x="0" y="1" z="0"/>"#,
    r#"</vertices>"#,
    r#"<triangles>"#,
    r#"<triangle v1="0" v2="1" v3="2"/>"#,
    r#"</triangles>"#,
    r#"</mesh>"#,
    r#"</object>"#,
    r#"</resources>"#,
    r#"<build>"#,
    r#"<item objectid="1"/>"#,
    r#"</build>"#,
    r#"</model>"#,
);

/// Pad `xml` with a trailing XML comment to exactly `target` bytes. The
/// loader's event loop ignores comment events, so the padded document parses
/// exactly like the unpadded one.
fn pad_xml_to_size(xml: &str, target: usize) -> Vec<u8> {
    assert!(
        xml.len() + 7 <= target,
        "target {target} too small to pad a {}-byte document",
        xml.len()
    );
    let mut padded = String::with_capacity(target);
    padded.push_str(xml);
    padded.push_str("<!--");
    padded.push_str(&" ".repeat(target - xml.len() - 7));
    padded.push_str("-->");
    assert_eq!(padded.len(), target);
    padded.into_bytes()
}

/// Build an in-memory 3MF archive carrying `members` and return its bytes.
fn build_3mf_bytes(members: &[(&str, Vec<u8>)]) -> Vec<u8> {
    use std::io::Cursor;
    let mut buf = Vec::new();
    {
        let cursor = Cursor::new(&mut buf);
        let mut writer = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, bytes) in members {
            writer.start_file(name, options).unwrap();
            writer.write_all(bytes).unwrap();
        }
        writer.finish().unwrap();
    }
    buf
}

/// Write `bytes` to a temp `.3mf` file.
fn temp_3mf_file(bytes: &[u8]) -> NamedTempFile {
    let mut f = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
    f.write_all(bytes).unwrap();
    f.flush().unwrap();
    f
}

/// 3MF whose `3D/3dmodel.model` member is exactly `member_bytes` long.
fn threemf_sized_model_file(member_bytes: usize) -> NamedTempFile {
    temp_3mf_file(&build_3mf_bytes(&[(
        "3D/3dmodel.model",
        pad_xml_to_size(MINIMAL_MODEL_XML, member_bytes),
    )]))
}

/// 3MF with a 512-byte main model and two 1000-byte sub-model members: each
/// sub-model is under a 1024-byte member cap, but their accumulated total
/// with the main model exceeds a 2048-byte total cap.
fn threemf_two_submodel_file() -> NamedTempFile {
    temp_3mf_file(&build_3mf_bytes(&[
        ("3D/3dmodel.model", pad_xml_to_size(MINIMAL_MODEL_XML, 512)),
        (
            "3D/Objects/a.model",
            pad_xml_to_size(MINIMAL_MODEL_XML, 1000),
        ),
        (
            "3D/Objects/b.model",
            pad_xml_to_size(MINIMAL_MODEL_XML, 1000),
        ),
    ]))
}

/// AC-N5 (packet 07 step 8): a 3MF whose `3D/3dmodel.model` member is 4096
/// bytes must be rejected at `max_3mf_member_bytes = 1024` with
/// `ThreeMfMemberTooLarge { byte_len: 4096, limit: 1024, .. }` naming that
/// member, and no partial MeshIR; the same archive at a cap equal to the
/// member size loads (the cap is inclusive — only OVER the cap is rejected).
/// Red-first evidence: HEAD loaded this exact fixture as `Ok(1)` with the
/// same options.
#[test]
fn load_3mf_member_over_the_limit_is_rejected() {
    let f = threemf_sized_model_file(4096);
    let tight = ModelLoadOptions {
        limits: ModelLoadLimits {
            max_3mf_member_bytes: 1024,
            max_3mf_total_bytes: 1024 * 1024,
        },
    };
    let err = load_model_with_options(f.path(), &tight)
        .expect_err("a 4096-byte model member must be rejected at a 1024-byte cap");
    let msg = err.to_string();
    match &err {
        ModelLoadError::ThreeMfMemberTooLarge {
            member,
            byte_len,
            limit,
        } => {
            assert_eq!(member.as_str(), "3D/3dmodel.model");
            assert_eq!(*byte_len, 4096);
            assert_eq!(*limit, 1024);
        }
        other => panic!("expected ThreeMfMemberTooLarge, got {other:?}"),
    }
    assert!(
        msg.contains("3D/3dmodel.model") && msg.contains("4096") && msg.contains("1024"),
        "display must name the member, the byte length and the limit: {msg}"
    );

    // The same archive at a cap equal to the member size loads.
    let inclusive = ModelLoadOptions {
        limits: ModelLoadLimits {
            max_3mf_member_bytes: 4096,
            max_3mf_total_bytes: 1024 * 1024,
        },
    };
    let mesh_ir = load_model_with_options(f.path(), &inclusive)
        .expect("the same archive loads at a 4096-byte cap");
    assert_eq!(mesh_ir.objects.len(), 1);
}

/// AC-N7 (packet 07 step 8): two sub-model members each under the member cap
/// whose accumulated total with the main model exceeds the total cap must be
/// rejected with an error naming the running total and the limit. Fixture: a
/// 512-byte main model plus two 1000-byte sub-models against
/// `max_3mf_member_bytes = 1024` / `max_3mf_total_bytes = 2048`; reading the
/// second sub-model would project the running total to 2512 > 2048.
/// Red-first evidence: HEAD loaded this exact fixture as `Ok(1)` with the
/// same options.
#[test]
fn load_3mf_total_bytes_over_the_limit_is_rejected() {
    let f = threemf_two_submodel_file();
    let options = ModelLoadOptions {
        limits: ModelLoadLimits {
            max_3mf_member_bytes: 1024,
            max_3mf_total_bytes: 2048,
        },
    };
    let err = load_model_with_options(f.path(), &options)
        .expect_err("an accumulated total over the cap must be rejected");
    let msg = err.to_string();
    match &err {
        ModelLoadError::ThreeMfMemberTooLarge {
            member,
            byte_len,
            limit,
        } => {
            assert_eq!(member.as_str(), "3D/Objects/b.model");
            assert_eq!(*byte_len, 2512, "byte_len is the projected running total");
            assert_eq!(*limit, 2048);
        }
        other => panic!("expected ThreeMfMemberTooLarge, got {other:?}"),
    }
    assert!(
        msg.contains("2512") && msg.contains("2048"),
        "display must name the running total and the limit: {msg}"
    );
}

/// Packet 07 (BUG-05): the `Metadata/model_settings.config` sidecar's
/// decompressed bytes count toward `max_3mf_total_bytes`. Fixture: a 512-byte
/// main model, a 1000-byte sidecar, and an 800-byte sub-model against a
/// 1024-byte member cap and a 2048-byte total cap. Every member fits the
/// member cap, and main+sidecar (1512) and main+sub-model (1312) each fit the
/// total cap alone, but main+sidecar+sub-model (2312) exceeds it.
/// Red-first evidence: before the fix the sidecar's 1000 bytes were not
/// subtracted from the remaining total, so the 800-byte sub-model loaded.
#[test]
fn load_3mf_sidecar_bytes_count_toward_the_total_limit() {
    const SIDECAR: &str = concat!(
        r#"<?xml version="1.0"?>"#,
        r#"<config>"#,
        r#"<object id="1">"#,
        r#"<metadata key="extruder" value="1"/>"#,
        r#"</object>"#,
        r#"</config>"#,
    );
    let f = temp_3mf_file(&build_3mf_bytes(&[
        ("3D/3dmodel.model", pad_xml_to_size(MINIMAL_MODEL_XML, 512)),
        (
            "Metadata/model_settings.config",
            pad_xml_to_size(SIDECAR, 1000),
        ),
        (
            "3D/Objects/a.model",
            pad_xml_to_size(MINIMAL_MODEL_XML, 800),
        ),
    ]));
    let options = ModelLoadOptions {
        limits: ModelLoadLimits {
            max_3mf_member_bytes: 1024,
            max_3mf_total_bytes: 2048,
        },
    };
    let err = load_model_with_options(f.path(), &options)
        .expect_err("sidecar bytes must count toward the 3MF total byte cap");
    let msg = err.to_string();
    match &err {
        ModelLoadError::ThreeMfMemberTooLarge {
            member,
            byte_len,
            limit,
        } => {
            assert_eq!(member.as_str(), "3D/Objects/a.model");
            assert_eq!(
                *byte_len, 2312,
                "byte_len is the projected running total including the sidecar"
            );
            assert_eq!(*limit, 2048);
        }
        other => panic!("expected ThreeMfMemberTooLarge, got {other:?}"),
    }
    assert!(
        msg.contains("2312") && msg.contains("2048"),
        "display must name the running total and the limit: {msg}"
    );
}

/// AC-7 (packet 07 step 7): a 3MF `<triangle>` naming a vertex ordinal past
/// its object's vertex table must fail the load as
/// `Mesh(IndexOutOfRange)`, not load silently with a bomb index sitting in the
/// table. Red-first evidence: HEAD loaded this exact fixture as `Ok(1)`.
#[test]
fn load_model_rejects_a_3mf_triangle_outside_its_object_vertex_table() {
    let f = threemf_custom_paint_file(
        r#"<vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#,
        r#"<triangle v1="0" v2="1" v3="7" />"#,
    );
    let err = load_model(f.path())
        .expect_err("vertex ordinal 7 against a 4-vertex table must be rejected");
    match &err {
        ModelLoadError::Mesh(inner) => {
            assert!(
                matches!(
                    inner,
                    MeshValidationError::IndexOutOfRange {
                        triangle: 0,
                        index: 7,
                        vertex_count: 4
                    }
                ),
                "expected IndexOutOfRange {{ triangle: 0, index: 7, vertex_count: 4 }}, got {inner:?}"
            );
            assert!(
                err.to_string().contains(&inner.to_string()),
                "ModelLoadError::Mesh display must delegate to the inner error: {err}"
            );
        }
        other => panic!("expected ModelLoadError::Mesh, got {other:?}"),
    }
}

/// AC-7 (packet 07 step 7): an STL carrying a NaN vertex must fail the load as
/// `Mesh(NonFiniteVertex)` naming the vertex ordinal. stl_io parses the NaN
/// bit pattern without complaint, so only the validator gate can reject it.
/// Red-first evidence: HEAD loaded this exact fixture as `Ok(1)` with the NaN
/// vertex at ordinal 2 in the deduped table.
#[test]
fn load_model_rejects_an_stl_with_a_nan_vertex() {
    let f = binary_stl_nan_vertex_file();
    let err = load_model(f.path()).expect_err("a NaN vertex must be rejected");
    match &err {
        ModelLoadError::Mesh(inner) => {
            assert!(
                matches!(inner, MeshValidationError::NonFiniteVertex { index: 2 }),
                "expected NonFiniteVertex {{ index: 2 }}, got {inner:?}"
            );
            assert!(
                err.to_string().contains(&inner.to_string()),
                "ModelLoadError::Mesh display must delegate to the inner error: {err}"
            );
        }
        other => panic!("expected ModelLoadError::Mesh, got {other:?}"),
    }
}

/// AC-7 (packet 07 step 7): an OBJ whose face references a `v NaN 0 0` vertex
/// must fail the load as `Mesh(NonFiniteVertex)`. The face reference is
/// load-bearing: tobj's `single_index` mode emits only face-referenced
/// vertices, so an unreferenced NaN vertex would be dropped and the load would
/// succeed. Red-first evidence: HEAD loaded this exact fixture as `Ok(1)` with
/// the NaN vertex at ordinal 2.
#[test]
fn load_model_rejects_an_obj_whose_face_references_a_nan_vertex() {
    let f = obj_nan_vertex_file();
    let err = load_model(f.path()).expect_err("a face-referenced NaN vertex must be rejected");
    match &err {
        ModelLoadError::Mesh(inner) => {
            assert!(
                matches!(inner, MeshValidationError::NonFiniteVertex { index: 2 }),
                "expected NonFiniteVertex {{ index: 2 }}, got {inner:?}"
            );
            assert!(
                err.to_string().contains(&inner.to_string()),
                "ModelLoadError::Mesh display must delegate to the inner error: {err}"
            );
        }
        other => panic!("expected ModelLoadError::Mesh, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// 3MF paint_fuzzy_skin tests
// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn load_stl_binary_cube() {
    let f = binary_stl_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);
    let its = &mesh_ir.objects[0].mesh;
    assert_eq!(its.indices.len(), 36, "12 triangles * 3 indices");
    assert!(!its.vertices.is_empty());
    // vertices are deduplicated: a cube has 8 unique vertices
    assert_eq!(its.vertices.len(), 8);
}

#[test]
fn load_stl_ascii_cube() {
    let f = ascii_stl_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);
    let its = &mesh_ir.objects[0].mesh;
    // ASCII cube with 4 triangles
    assert_eq!(its.indices.len(), 12, "4 triangles * 3 indices");
    assert!(!its.vertices.is_empty());
}

#[test]
fn load_obj_cube() {
    let f = obj_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);
    let its = &mesh_ir.objects[0].mesh;
    assert_eq!(its.indices.len(), 36, "12 triangles * 3 indices");
    assert_eq!(its.vertices.len(), 8, "cube has 8 unique vertices");
}

#[test]
fn load_3mf_cube() {
    let f = threemf_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);
    let its = &mesh_ir.objects[0].mesh;
    assert_eq!(its.indices.len(), 36, "12 triangles * 3 indices");
    assert_eq!(its.vertices.len(), 8, "cube has 8 unique vertices");
}

#[test]
fn detect_format_by_extension() {
    assert_eq!(detect_format("model.stl").unwrap(), ModelFormat::Stl);
    assert_eq!(detect_format("model.STL").unwrap(), ModelFormat::Stl);
    assert_eq!(detect_format("model.obj").unwrap(), ModelFormat::Obj);
    assert_eq!(detect_format("model.OBJ").unwrap(), ModelFormat::Obj);
    assert_eq!(detect_format("model.3mf").unwrap(), ModelFormat::ThreeMf);
    assert_eq!(detect_format("model.3MF").unwrap(), ModelFormat::ThreeMf);
}

#[test]
fn unknown_extension_error() {
    let err = detect_format("model.xyz").unwrap_err();
    assert!(matches!(err, ModelLoadError::UnsupportedFormat(_)));
}

#[test]
fn nonexistent_file_error() {
    let err = load_model(&PathBuf::from("/nonexistent/model.stl")).unwrap_err();
    assert!(matches!(err, ModelLoadError::Io(_)));
}

#[test]
fn load_model_produces_mesh_ir() {
    let f = binary_stl_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.schema_version.major, 1);
    assert!(!mesh_ir.objects.is_empty());
    // Each object has an identity transform
    let transform = mesh_ir.objects[0].transform;
    assert_eq!(transform.matrix[0], 1.0, "identity diagonal");
    assert_eq!(transform.matrix[5], 1.0, "identity diagonal");
    assert_eq!(transform.matrix[10], 1.0, "identity diagonal");
    assert_eq!(transform.matrix[15], 1.0, "identity diagonal");
}

#[test]
fn bounding_box_computed() {
    let f = binary_stl_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    let bb = mesh_ir.build_volume;
    // Unit cube: min ~(0,0,0), max ~(1,1,1)
    assert!((bb.min.x - 0.0).abs() < 1e-5);
    assert!((bb.min.y - 0.0).abs() < 1e-5);
    assert!((bb.min.z - 0.0).abs() < 1e-5);
    assert!((bb.max.x - 1.0).abs() < 1e-5);
    assert!((bb.max.y - 1.0).abs() < 1e-5);
    assert!((bb.max.z - 1.0).abs() < 1e-5);
}

// ---------------------------------------------------------------------------
// 3MF paint_fuzzy_skin tests
// ---------------------------------------------------------------------------

fn threemf_paint_file(triangle_xml: &str) -> NamedTempFile {
    use std::io::Cursor;
    let model_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<model unit="millimeter" xmlns="http://schemas.microsoft.com/3dmanufacturing/core/2015/02">
  <resources>
    <object id="1" type="model">
      <mesh>
        <vertices>
          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />
        </vertices>
        <triangles>
{triangle_xml}
        </triangles>
      </mesh>
    </object>
  </resources>
  <build>
    <item objectid="1" />
  </build>
</model>"#
    );

    let mut buf = Vec::new();
    {
        let cursor = Cursor::new(&mut buf);
        let mut zip_writer = zip::ZipWriter::new(cursor);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip_writer.start_file("3D/3dmodel.model", options).unwrap();
        zip_writer.write_all(model_xml.as_bytes()).unwrap();
        zip_writer.finish().unwrap();
    }

    let mut f = tempfile::Builder::new().suffix(".3mf").tempfile().unwrap();
    f.write_all(&buf).unwrap();
    f.flush().unwrap();
    f
}

#[test]
fn load_3mf_extracts_fuzzy_skin_facets() {
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_fuzzy_skin="4" />
          <triangle v1="0" v2="2" v3="3" />"#;
    let f = threemf_paint_file(triangle_xml);
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);

    let paint_data = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data should be present");
    assert_eq!(paint_data.layers.len(), 1);
    assert_eq!(paint_data.layers[0].semantic, PaintSemantic::FuzzySkin);

    let its = &mesh_ir.objects[0].mesh;
    let facet_count = its.indices.len() / 3;
    assert_eq!(paint_data.layers[0].facet_values.len(), facet_count);
    assert_eq!(facet_count, 2);

    let has_painted = paint_data.layers[0]
        .facet_values
        .iter()
        .any(|v| matches!(v, Some(PaintValue::Flag(true))));
    assert!(has_painted, "at least one facet should be painted");
    assert!(paint_data.layers[0].strokes.is_empty());
}

#[test]
fn load_3mf_malformed_fuzzy_skin_rejects() {
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_fuzzy_skin="999" />"#;
    let f = threemf_paint_file(triangle_xml);
    let err = load_model(f.path()).unwrap_err();
    assert!(
        matches!(err, ModelLoadError::PaintMetadata { .. }),
        "expected PaintMetadata error, got {:?}",
        err
    );
}

#[test]
fn load_3mf_without_paint_returns_none() {
    let f = threemf_cube_file();
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);
    assert!(
        mesh_ir.objects[0].paint_data.is_none(),
        "paint_data should be None when no paint attributes are present"
    );
}

#[test]
fn load_3mf_extracts_support_facets() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />
          <vertex x="0" y="0" z="1" />
          <vertex x="1" y="0" z="1" />
          <vertex x="1" y="1" z="1" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_supports="4" />
          <triangle v1="0" v2="2" v3="3" paint_supports="8" />
          <triangle v1="4" v2="5" v3="6" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);

    let paint_data = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data should be present");
    assert_eq!(paint_data.layers.len(), 2);

    let its = &mesh_ir.objects[0].mesh;
    let facet_count = its.indices.len() / 3;
    assert_eq!(facet_count, 3);

    let enforcer_layer = paint_data
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::SupportEnforcer)
        .expect("SupportEnforcer layer should exist");
    assert_eq!(enforcer_layer.facet_values.len(), facet_count);
    assert_eq!(enforcer_layer.facet_values[0], Some(PaintValue::Flag(true)));
    assert_eq!(enforcer_layer.facet_values[1], None);
    assert_eq!(enforcer_layer.facet_values[2], None);

    let blocker_layer = paint_data
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::SupportBlocker)
        .expect("SupportBlocker layer should exist");
    assert_eq!(blocker_layer.facet_values.len(), facet_count);
    assert_eq!(blocker_layer.facet_values[0], None);
    assert_eq!(blocker_layer.facet_values[1], Some(PaintValue::Flag(true)));
    assert_eq!(blocker_layer.facet_values[2], None);
}

#[test]
fn load_3mf_extracts_seam_facets() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_seam="4" />
          <triangle v1="0" v2="2" v3="3" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);

    let paint_data = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data should be present");

    let its = &mesh_ir.objects[0].mesh;
    let facet_count = its.indices.len() / 3;
    assert_eq!(facet_count, 2);

    let seam_layer = paint_data
        .layers
        .iter()
        .find(|l| matches!(l.semantic, PaintSemantic::Custom(ref s) if s == "seam_enforcer"))
        .expect("seam_enforcer layer should exist");
    assert_eq!(seam_layer.facet_values.len(), facet_count);
    assert_eq!(seam_layer.facet_values[0], Some(PaintValue::Flag(true)));
    assert_eq!(seam_layer.facet_values[1], None);
}

#[test]
fn load_3mf_extracts_mmu_color() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />
          <vertex x="0" y="0" z="1" />
          <vertex x="1" y="0" z="1" />
          <vertex x="1" y="1" z="1" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_color="4" />
          <triangle v1="0" v2="2" v3="3" paint_color="8" />
          <triangle v1="4" v2="5" v3="6" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh_ir = load_model(f.path()).unwrap();
    assert_eq!(mesh_ir.objects.len(), 1);

    let paint_data = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data should be present");

    let its = &mesh_ir.objects[0].mesh;
    let facet_count = its.indices.len() / 3;
    assert_eq!(facet_count, 3);

    let color_layer = paint_data
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("Material layer should exist");
    assert_eq!(color_layer.facet_values.len(), facet_count);
    assert_eq!(color_layer.facet_values[0], Some(PaintValue::ToolIndex(0)));
    assert_eq!(color_layer.facet_values[1], Some(PaintValue::ToolIndex(1)));
    assert_eq!(color_layer.facet_values[2], None);
}

/// `paint_color` accepts states up to canonical `EnforcerBlockerType::ExtruderMax`
/// (32), including inside subdivided facets, and maps state N to
/// `ToolIndex(N - 1)`. A subdivided facet's per-leaf strokes are authoritative:
/// the shared decoder clears the coarse per-facet dominant after a non-empty
/// stroke set (packet 02 step 4), so the `"1FC4443"` triangle reports `None`
/// in `facet_values` while its four strokes carry the leaf tools.
#[test]
fn load_3mf_paint_color_accepts_up_to_32_states() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    // "EC" = state 17, "EFC" = state 32. "1FC4443" is a three-side split with
    // three state-1 leaves and one state-19 leaf.
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_color="EC" />
          <triangle v1="0" v2="2" v3="3" paint_color="EFC" />
          <triangle v1="1" v2="2" v3="3" paint_color="1FC4443" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh_ir = load_model(f.path()).unwrap();
    let layer = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint data should exist")
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("Material layer should exist");
    assert_eq!(
        layer.facet_values,
        vec![
            Some(PaintValue::ToolIndex(16)),
            Some(PaintValue::ToolIndex(31)),
            // The subdivided facet's coarse dominant is cleared: its paint
            // lives only in the per-leaf strokes below.
            None,
        ]
    );
    let mut stroke_values: Vec<PaintValue> =
        layer.strokes.iter().map(|s| s.value.clone()).collect();
    stroke_values.sort_by_key(|v| match v {
        PaintValue::ToolIndex(tool) => *tool,
        other => panic!("non-tool Material stroke value {other:?}"),
    });
    assert_eq!(
        stroke_values,
        vec![
            PaintValue::ToolIndex(0),
            PaintValue::ToolIndex(0),
            PaintValue::ToolIndex(0),
            PaintValue::ToolIndex(18),
        ]
    );
}

/// State 33 is past the limit, whether it is the whole facet or one leaf of a
/// subdivided facet whose dominant state is in range.
#[test]
fn load_3mf_paint_color_rejects_state_33() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    for hex in ["FFC", "FFC4443"] {
        let triangle_xml =
            format!(r#"          <triangle v1="0" v2="1" v3="2" paint_color="{hex}" />"#);
        let f = threemf_custom_paint_file(vertices_xml, &triangle_xml);
        let err = load_model(f.path()).unwrap_err();
        assert!(
            matches!(err, ModelLoadError::PaintMetadata { .. })
                && err.to_string().contains("paint_color state 33"),
            "{hex}: expected a state-33 rejection, got {err:?}"
        );
    }
}

#[test]
fn load_3mf_malformed_support_value_rejects() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_supports="16" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let err = load_model(f.path()).unwrap_err();
    assert!(
        matches!(err, ModelLoadError::PaintMetadata { .. }),
        "expected PaintMetadata error, got {:?}",
        err
    );
}

#[test]
fn load_3mf_truncated_paint_tree_rejects() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_color="101" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let err = load_model(f.path()).unwrap_err();
    assert!(
        err.to_string().contains("unexpected end"),
        "expected truncated tree error, got {:?}",
        err
    );
}

#[test]
fn load_3mf_invalid_paint_hex_rejects() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_fuzzy_skin="GG" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let err = load_model(f.path()).unwrap_err();
    assert!(
        matches!(err, ModelLoadError::PaintMetadata { .. }),
        "expected PaintMetadata error, got {:?}",
        err
    );
    assert!(
        err.to_string().contains("invalid hex digit"),
        "expected 'invalid hex digit' in error message, got {:?}",
        err
    );
}

// NOTE (packet 02, step 4, ADR-0064): `load_3mf_subdivision_dominant_state`
// is retired in favour of `load_3mf_subdivided_only_paint_keeps_material_strokes`
// below. Both drove the same `paint_color="401"` fixture; the old test pinned
// the pre-fix contract (coarse per-facet dominant `Some(ToolIndex(0))`), which
// the shared decoder's subdivided-colour reset deliberately replaces — the
// per-leaf strokes are now the facet's only Material authority. Keeping both
// would assert the same three facts twice with contradictory expectations.

/// AC-6 (packet 02): a 3MF whose ONLY painted facet is a subdivided
/// `paint_color` keeps its paint. `"401"` is a root split into a state-0 leaf
/// and a state-1 leaf, so the single stroke carries ToolIndex(0). The
/// subdivided-colour reset clears the coarse per-facet dominant, so the
/// facet's Material authority lives only in the per-leaf strokes — and
/// `build_paint_data` must still push the Material layer when every
/// `color_states` entry was cleared.
#[test]
fn load_3mf_subdivided_only_paint_keeps_material_strokes() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_color="401" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh_ir = load_model(f.path()).unwrap();
    let paint_data = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some: the subdivided facet's strokes are its paint");
    let material = paint_data
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("Material layer must be present even when every color_state was cleared");
    assert_eq!(
        material.facet_values[0], None,
        "the subdivided-colour reset clears the coarse per-facet dominant, got {:?}",
        material.facet_values[0]
    );
    assert!(
        !material.strokes.is_empty(),
        "the subdivided facet's per-leaf strokes must survive the reset"
    );
    for stroke in &material.strokes {
        assert_eq!(
            stroke.value,
            PaintValue::ToolIndex(0),
            "every leaf of paint_color=\"401\" is state 1, got {:?}",
            stroke.value
        );
    }
}

/// Packet 02 AC-N3 regression guard, updated for packet 07 step 7: a painted
/// triangle naming a vertex outside the table must not panic. `paint_supports="441"`
/// is a root split into two state-1 leaves (subdivided, dominant state 1 =
/// enforcer), and the main path used to index `mc.vertices[7]` unchecked and
/// panic; the shared decoder still skips the stroke decode (pinned at the parse
/// seam by `loader::tests::parse_3mf_painted_out_of_range_triangle_keeps_facet_value`
/// in `src/loader.rs`). What changed in packet 07: AC-7 makes `load_model`
/// reject any 3MF whose triangle references a vertex ordinal outside its
/// object's vertex list with `ModelLoadError::Mesh(IndexOutOfRange)`, so these
/// fixtures no longer load at all — on the inline path, the `p:path` sub-model
/// path, and the unpainted control alike. The no-panic property is preserved
/// and strengthened: a regression to unchecked vertex indexing in the decoder
/// would panic during parsing, before the typed error could be returned, and
/// fail this test.
#[test]
fn load_3mf_painted_triangle_out_of_range_vertex_does_not_panic() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="1" y="1" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let painted_triangle = r#"          <triangle v1="7" v2="1" v3="2" paint_supports="441" />"#;

    // Every leg must return the same typed rejection — and must not panic on
    // the way there (a panic would unwind through `expect_err` and fail here).
    let assert_rejected = |path: &std::path::Path, leg: &str| {
        let err = load_model(path).expect_err(&format!("{leg} must be rejected, not loaded"));
        match &err {
            ModelLoadError::Mesh(MeshValidationError::IndexOutOfRange {
                triangle: 0,
                index: 7,
                vertex_count: 4,
            }) => {}
            other => panic!(
                "{leg}: expected Mesh(IndexOutOfRange {{ triangle: 0, index: 7, vertex_count: 4 }}), got {other:?}"
            ),
        }
    };

    // Main path: the object XML inline in 3D/3dmodel.model.
    let f = threemf_custom_paint_file(vertices_xml, painted_triangle);
    assert_rejected(f.path(), "main path");

    // Sub-model path: the same object XML via a p:path reference — the gate
    // covers the sub-model leg too.
    let g = threemf_submodel_file(painted_triangle);
    assert_rejected(g.path(), "sub-model path");

    // Unpainted control: the same out-of-range indices with no paint are
    // rejected identically. Packet 07 removed the old "loads exactly as
    // before" contract; the loader rejects, it never filters.
    let h = threemf_custom_paint_file(
        vertices_xml,
        r#"          <triangle v1="7" v2="1" v3="2" />"#,
    );
    assert_rejected(h.path(), "unpainted control");
}

// NOTE (packet 89, Step 6): two retired-benchy load tests that previously sat
// here (Material+SupportEnforcer presence; strokes populated) were deleted
// because they are fully duplicated by the `cube_4color_*` block below —
// Material/ToolIndex/strokes coverage now comes from
// `load_3mf_cube_4color_loads`, `load_3mf_cube_4color_strokes_populated`, and
// `load_3mf_cube_4color_material_spans_4_tool_indices`. The retired fixture
// additionally carried `paint_supports` painting, which `cube_4color.3mf`
// intentionally does not — that signal moves to the executor-side support
// suites and is not a model_loader concern.

#[test]
fn load_3mf_wholefacet_has_no_strokes() {
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_color="4" />"#;
    let f = threemf_paint_file(triangle_xml);
    let mesh_ir = load_model(f.path()).expect("should load");
    for obj in &mesh_ir.objects {
        if let Some(pd) = &obj.paint_data {
            for layer in &pd.layers {
                assert!(
                    layer.strokes.is_empty(),
                    "whole-facet paint should produce no strokes, semantic={:?}",
                    layer.semantic
                );
            }
        }
    }
}

// NOTE (packet 89, Step 6): the four `load_3mf_4color_*` tests that previously
// sat here (mmu_and_support_layers, material_spans_four_tool_indices,
// support_enforcer_has_facets, layer_count_at_least_two) were deleted as
// duplicates of the cube_4color block below. The Material-layer/ToolIndex
// coverage is preserved by `load_3mf_cube_4color_material_spans_4_tool_indices`
// (which asserts EXACTLY 4 distinct indices — a strengthening over the prior
// `>= 4` retired-fixture bound). The support-layer assertions tested a fixture
// property (`paint_supports` in the retired multi-color 3MF) that
// `cube_4color.3mf` intentionally does not carry; that signal is covered by
// the executor-side support suites and is not a model_loader concern.

// ---------------------------------------------------------------------------
// cube_4color.3mf loader tests
// ---------------------------------------------------------------------------

fn cube_4color_path() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/cube_4color.3mf"
    ))
}

fn cube_fuzzy_painted_path() -> PathBuf {
    PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/cube_fuzzyPainted.3mf"
    ))
}

#[test]
fn load_3mf_cube_4color_loads() {
    let path = cube_4color_path();
    let result = load_model(&path);
    assert!(result.is_ok(), "expected Ok, got: {:?}", result.err());
    let mesh_ir = result.unwrap();
    let pd = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some");
    let has_material = pd
        .layers
        .iter()
        .any(|l| matches!(l.semantic, PaintSemantic::Material));
    assert!(has_material, "expected Material layer in cube_4color");
}

#[test]
fn load_3mf_cube_4color_material_spans_4_tool_indices() {
    let path = cube_4color_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let mat = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("no Material layer");
    // Both paint channels count (packet 02 step 4): a subdivided facet's tool
    // lives only in `strokes` after the decoder's colour reset, so the span
    // is the union of `facet_values` and `stroke.value` ToolIndex values.
    let indices: std::collections::HashSet<u32> = mat
        .facet_values
        .iter()
        .filter_map(|v| {
            if let Some(PaintValue::ToolIndex(n)) = v {
                Some(*n)
            } else {
                None
            }
        })
        .chain(mat.strokes.iter().filter_map(|s| {
            if let PaintValue::ToolIndex(n) = &s.value {
                Some(*n)
            } else {
                None
            }
        }))
        .collect();
    assert_eq!(
        indices.len(),
        4,
        "expected exactly 4 distinct ToolIndex values (0=orange, 1=green, 2=blue, 3=red), got {}: {:?}",
        indices.len(),
        indices
    );
    for expected in [0, 1, 2, 3] {
        assert!(
            indices.contains(&expected),
            "expected ToolIndex({expected}) present"
        );
    }
}

#[test]
fn load_3mf_cube_4color_strokes_populated() {
    let path = cube_4color_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let mat = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("no Material layer");
    assert!(
        !mat.strokes.is_empty(),
        "Material strokes must be non-empty; cube_4color has hex subdivision (circles, banding)"
    );
    for stroke in &mat.strokes {
        for tri in &stroke.triangles {
            let [a, b, c] = tri;
            assert!(
                a != b && b != c && a != c,
                "degenerate stroke triangle found: a={a:?} b={b:?} c={c:?}"
            );
        }
    }
}

#[test]
fn load_3mf_cube_4color_no_fuzzy_layer() {
    let path = cube_4color_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let has_fuzzy = pd
        .layers
        .iter()
        .any(|l| l.semantic == PaintSemantic::FuzzySkin);
    assert!(
        !has_fuzzy,
        "cube_4color has no fuzzy skin painting; FuzzySkin layer must be absent"
    );
}

#[test]
fn load_3mf_cube_4color_facet_coverage() {
    let path = cube_4color_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let mat = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("no Material layer");
    let facet_count = mat.facet_values.len();
    assert_eq!(facet_count, 12, "cube has 12 triangles");
    // Paint has two mutually-exclusive per-facet representations:
    //   * SOLID-painted facets (a single colour over the whole triangle, encoded
    //     in 1-2 hex chars) carry a per-facet Material value in `facet_values`.
    //   * SUBDIVIDED facets (the front circles and left stripes) carry their paint
    //     as per-leaf `strokes`; their `facet_values` entry is None so phase3 does
    //     not also project a coarse half-face line that would conflict with the
    //     strokes (spurious colour boundary on the triangle diagonal).
    // The cube_4color fixture has 7 solid-painted facets (top/bottom/back/right),
    // 4 subdivided facets (front + left), and 1 genuinely unpainted facet.
    let facet_painted: usize = mat
        .facet_values
        .iter()
        .filter(|v| matches!(v, Some(PaintValue::ToolIndex(_))))
        .count();
    let none: usize = mat.facet_values.iter().filter(|v| v.is_none()).count();
    assert_eq!(facet_painted + none, 12, "all facets accounted for");
    assert_eq!(
        facet_painted, 7,
        "the 7 solid-painted facets carry per-facet Material values, got {facet_painted}"
    );
    assert_eq!(
        none, 5,
        "the 4 subdivided facets (colour reset moves them to strokes) plus the 1 unpainted facet are None, got {none}"
    );
    assert!(
        !mat.strokes.is_empty(),
        "subdivided facets (circles/stripes) must carry Material strokes"
    );
}

// GAP: no real exported multi-layer (>= 2 paint layers) 3MF fixture exists.
// - No in-tree real exported 3MF carries two or more paint channels.
// - The synthetic multi-layer arm is covered by `load_3mf_extracts_support_facets`.
// - Restoring the real-file arm needs a fixture with, for example,
//   `paint_supports` plus `paint_color` on one object.
// - The real-file SupportEnforcer arm below is a BambuStudio export
//   (`resources/bridge_support_enforcers.3mf`), which counts as the real
//   exported-file arm.
// - That fixture reaches SupportEnforcer only (it has no state-2 leaf), so the
//   real-file SupportBlocker arm is also open; Blocker is covered synthetically
//   by `load_3mf_extracts_support_facets`.
// - Tracked in the `model-io` row of section 7 of
//   `docs/specs/test-quality-remediation-plan.md`.

/// A real BambuStudio export with `paint_supports` painting yields exactly one
/// SupportEnforcer layer on one object, with its sub-facet strokes.
#[test]
fn support_enforcer_paint_from_real_3mf_fixture() {
    let path = PathBuf::from(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../resources/bridge_support_enforcers.3mf"
    ));
    assert!(
        path.exists(),
        "bridge_support_enforcers.3mf fixture missing: {}",
        path.display()
    );
    let mesh_ir = load_model(&path).unwrap();
    assert_eq!(mesh_ir.objects.len(), 3);

    let painted: Vec<_> = mesh_ir
        .objects
        .iter()
        .filter(|o| o.paint_data.is_some())
        .collect();
    assert_eq!(painted.len(), 1, "exactly one object carries paint data");
    let object = painted[0];
    let layers = &object.paint_data.as_ref().unwrap().layers;

    // No `paint_supports` string holds a state-2 leaf, so there is no
    // SupportBlocker layer.
    let semantics: Vec<&PaintSemantic> = layers.iter().map(|l| &l.semantic).collect();
    assert_eq!(semantics, vec![&PaintSemantic::SupportEnforcer]);
    let layer = &layers[0];

    // `bridge.obj_3.model` carries `paint_supports` on 2 triangles.
    assert_eq!(layer.facet_values.len(), object.mesh.indices.len() / 3);
    let enforced = layer
        .facet_values
        .iter()
        .filter(|v| **v == Some(PaintValue::Flag(true)))
        .count();
    assert_eq!(enforced, 2, "enforcer-painted facet count");
    let unpainted = layer.facet_values.iter().filter(|v| v.is_none()).count();
    assert_eq!(unpainted, layer.facet_values.len() - 2, "other facets");

    // State-1 leaf counts of the two `paint_supports` trees, from a nibble-tree
    // walk independent of the backend decoder: 3924 + 4975.
    assert_eq!(layer.strokes.len(), 8899, "sub-facet stroke count");
    for (i, stroke) in layer.strokes.iter().enumerate() {
        assert_eq!(
            stroke.semantic,
            PaintSemantic::SupportEnforcer,
            "stroke[{i}] semantic"
        );
        assert_eq!(stroke.value, PaintValue::Flag(true), "stroke[{i}] value");
    }
}

// ---------------------------------------------------------------------------
// cube_fuzzyPainted.3mf loader tests
// ---------------------------------------------------------------------------

#[test]
fn load_3mf_cube_fuzzy_painted_loads() {
    let path = cube_fuzzy_painted_path();
    let result = load_model(&path);
    assert!(result.is_ok(), "expected Ok, got: {:?}", result.err());
    let mesh_ir = result.unwrap();
    let pd = mesh_ir.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some");
    let has_fuzzy = pd
        .layers
        .iter()
        .any(|l| l.semantic == PaintSemantic::FuzzySkin);
    assert!(has_fuzzy, "expected FuzzySkin layer in cube_fuzzyPainted");
}

#[test]
fn load_3mf_cube_fuzzy_painted_partial_coverage() {
    let path = cube_fuzzy_painted_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let fuzzy = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::FuzzySkin)
        .expect("no FuzzySkin layer");
    let painted: usize = fuzzy
        .facet_values
        .iter()
        .filter(|v| matches!(v, Some(PaintValue::Flag(true))))
        .count();
    let unpainted: usize = fuzzy.facet_values.iter().filter(|v| v.is_none()).count();
    assert_eq!(
        painted, 7,
        "expected 7 facets FuzzySkin Flag(true) (front fully+fuzzy circle+ back half), got {painted}"
    );
    assert_eq!(
        unpainted, 5,
        "expected 5 facets unpainted FuzzySkin (left+back half+bottom), got {unpainted}"
    );
    assert_eq!(painted + unpainted, 12, "all 12 facets accounted for");
}

#[test]
fn load_3mf_cube_fuzzy_painted_facet_count_matches_mesh() {
    let path = cube_fuzzy_painted_path();
    let mesh = load_model(&path).unwrap();
    let tri_count = mesh.objects[0].mesh.indices.len() / 3;
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let fuzzy = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::FuzzySkin)
        .expect("no FuzzySkin layer");
    assert_eq!(
        fuzzy.facet_values.len(),
        tri_count,
        "facet_values length {} must match triangle count {}",
        fuzzy.facet_values.len(),
        tri_count
    );
}

#[test]
fn load_3mf_cube_fuzzy_painted_no_material_layer() {
    let path = cube_fuzzy_painted_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let has_material = pd
        .layers
        .iter()
        .any(|l| l.semantic == PaintSemantic::Material);
    assert!(
        !has_material,
        "cube_fuzzyPainted has no paint_color attributes; Material layer must be absent"
    );
}

#[test]
fn load_3mf_cube_fuzzy_painted_fuzzy_strokes_populated() {
    // Pre-P98: fuzzy_skin sub-facet hex strokes were dropped (hardcoded Vec::new() returned an
    // empty strokes vec). Post-P98 (Step 2): decode_strokes_for_channel is wired for
    // paint_fuzzy_skin, so hex subdivision (circles) now produces PaintStrokes and strokes is
    // non-empty at the loader level. cube_fuzzyPainted.3mf has hex subdivision on some facets.
    let path = cube_fuzzy_painted_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0].paint_data.as_ref().unwrap();
    let fuzzy = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::FuzzySkin)
        .expect("no FuzzySkin layer");
    assert!(
        !fuzzy.strokes.is_empty(),
        "FuzzySkin strokes must be non-empty: Step 2 decodes hex subdivision in cube_fuzzyPainted.3mf"
    );
}

// ---------------------------------------------------------------------------
// Packet 98: paint-channel symmetry — sub-facet stroke tests (Step 3)
//
// Hex "401" encoding (OrcaSlicer nibble-reversed storage):
//   raw hex chars: '4','0','1'
//   parse_nibbles reverses → bytes ['1','0','4'] → nibbles [1, 0, 4]
//   walk:  nibble[0]=1, split_type=1 (non-leaf, 2 children), special_side=0
//          children iterated in REVERSE:
//            nibble[1]=0, split_type=0 (leaf), state_bits=0, state=0 → skip
//            nibble[2]=4, split_type=0 (leaf), state_bits=1, state=1 → push stroke
//   Result: 1 sub-facet stroke with state=1; dominant whole-face state also=1 (≠0).
//   Both conditions for stroke decode pass: hex.len()=3>2, *_state=Some(1)≠0.
// ---------------------------------------------------------------------------

/// AC: paint_color sub-facet strokes are decoded and exposed as PaintStroke{Material, ToolIndex}.
///
/// Uses cube_4color.3mf which has hex subdivision (paint circles) on the Material channel.
#[test]
fn paint_color_subfacet_strokes_decoded() {
    let path = cube_4color_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some");
    let mat = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::Material)
        .expect("Material layer must exist in cube_4color");
    assert!(
        !mat.strokes.is_empty(),
        "Material strokes must be non-empty: cube_4color has hex subdivision on paint_color"
    );
    let has_tool_index_stroke = mat.strokes.iter().any(|s| {
        s.semantic == PaintSemantic::Material && matches!(s.value, PaintValue::ToolIndex(_))
    });
    assert!(
        has_tool_index_stroke,
        "at least one Material stroke must have value=ToolIndex(n); got strokes: {:?}",
        mat.strokes
            .iter()
            .map(|s| (&s.semantic, &s.value))
            .collect::<Vec<_>>()
    );
}

/// AC: paint_supports sub-facet strokes are decoded into SupportEnforcer/SupportBlocker PaintStrokes.
///
/// Hex "401" on paint_supports → state=1 → SupportEnforcer stroke with Flag(true).
/// Triangle vertices chosen to be non-degenerate; midpoint(v1,v2)=(0.5,0.5,0) is also distinct.
#[test]
fn paint_supports_subfacet_strokes_decoded() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    // paint_supports="401": dominant state=1 → SupportEnforcer; sub-facet stroke state=1 → SupportEnforcer+Flag(true)
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_supports="401" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh = load_model(f.path()).expect("should load paint_supports subfacet 3MF");
    let pd = mesh.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some");
    let enforcer = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::SupportEnforcer)
        .expect("SupportEnforcer layer must exist for paint_supports state=1");
    assert!(
        !enforcer.strokes.is_empty(),
        "SupportEnforcer strokes must be non-empty for hex '401'"
    );
    let has_enforcer_stroke = enforcer
        .strokes
        .iter()
        .any(|s| s.semantic == PaintSemantic::SupportEnforcer && s.value == PaintValue::Flag(true));
    assert!(
        has_enforcer_stroke,
        "at least one stroke must have semantic=SupportEnforcer, value=Flag(true)"
    );
}

/// AC: paint_seam sub-facet strokes are decoded into Custom("seam_enforcer")/Custom("seam_blocker") PaintStrokes.
///
/// Hex "401" on paint_seam → state=1 → seam_enforcer stroke with Flag(true).
#[test]
fn paint_seam_subfacet_strokes_decoded() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    // paint_seam="401": dominant state=1 → seam_enforcer; sub-facet stroke state=1 → Custom("seam_enforcer")+Flag(true)
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_seam="401" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh = load_model(f.path()).expect("should load paint_seam subfacet 3MF");
    let pd = mesh.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some");
    let seam = pd
        .layers
        .iter()
        .find(|l| matches!(&l.semantic, PaintSemantic::Custom(s) if s == "seam_enforcer"))
        .expect("seam_enforcer layer must exist for paint_seam state=1");
    assert!(
        !seam.strokes.is_empty(),
        "seam_enforcer strokes must be non-empty for hex '401'"
    );
    let has_seam_stroke = seam.strokes.iter().any(|s| {
        matches!(&s.semantic, PaintSemantic::Custom(n) if n == "seam_enforcer")
            && s.value == PaintValue::Flag(true)
    });
    assert!(
        has_seam_stroke,
        "at least one stroke must have semantic=Custom('seam_enforcer'), value=Flag(true)"
    );
}

/// AC: paint_fuzzy_skin sub-facet strokes are decoded and exposed as PaintStroke{FuzzySkin, Flag(true)}.
///
/// Uses cube_fuzzyPainted.3mf which has hex subdivision (paint circles) on the FuzzySkin channel.
/// Step 2 wired decode_strokes_for_channel for this channel; strokes are no longer hardcoded empty.
#[test]
fn paint_fuzzy_skin_subfacet_strokes_decoded() {
    let path = cube_fuzzy_painted_path();
    let mesh = load_model(&path).unwrap();
    let pd = mesh.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be Some");
    let fuzzy = pd
        .layers
        .iter()
        .find(|l| l.semantic == PaintSemantic::FuzzySkin)
        .expect("FuzzySkin layer must exist in cube_fuzzyPainted");
    assert!(
        !fuzzy.strokes.is_empty(),
        "FuzzySkin strokes must be non-empty: cube_fuzzyPainted has hex subdivision (circles)"
    );
    let has_fuzzy_stroke = fuzzy
        .strokes
        .iter()
        .any(|s| s.semantic == PaintSemantic::FuzzySkin && s.value == PaintValue::Flag(true));
    assert!(
        has_fuzzy_stroke,
        "at least one FuzzySkin stroke must have value=Flag(true)"
    );
}

/// Regression: `paint_supports`, `paint_seam`, and `paint_fuzzy_skin` must check
/// root-node subdivision (`is_subdivided`), not raw string length `hex.len() > 2`.
/// A padded unsplit facet value like `"  4  "` has `len() == 5 > 2` yet its root
/// nibble `0x4` has low two bits `0` (not split), so it must produce a facet-level
/// paint layer with zero sub-facet strokes.
#[test]
fn non_color_paint_uses_root_subdivision_check_not_length() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="10" y="0" z="0" />
          <vertex x="0" y="10" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_supports="  4  " paint_seam="  4  " paint_fuzzy_skin="  4  " />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh = load_model(f.path()).expect("padded unsplit non-color paint must load");
    let pd = mesh.objects[0]
        .paint_data
        .as_ref()
        .expect("paint_data must be present");

    for semantic in [
        PaintSemantic::SupportEnforcer,
        PaintSemantic::Custom("seam_enforcer".to_string()),
        PaintSemantic::FuzzySkin,
    ] {
        let layer = pd
            .layers
            .iter()
            .find(|l| l.semantic == semantic)
            .unwrap_or_else(|| panic!("expected paint layer for {semantic:?}"));
        assert_eq!(
            layer.facet_values.len(),
            1,
            "unsplit facet should record facet-level paint for {semantic:?}"
        );
        assert!(
            layer.strokes.is_empty(),
            "unsplit padded hex must not emit sub-facet strokes for {semantic:?}, got {:?}",
            layer.strokes
        );
    }
}

/// AC: a malformed paint_seam hex returns ModelLoadError (not a panic).
///
/// "ZZZZ" contains invalid hex digits; parse_nibbles propagates PaintMetadata immediately
/// when decode_paint_hex_state is called during attribute parsing.
#[test]
fn paint_seam_malformed_hex_rejected() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_seam="ZZZZ" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let err = load_model(f.path()).unwrap_err();
    assert!(
        matches!(err, ModelLoadError::PaintMetadata { .. }),
        "expected PaintMetadata error for malformed seam hex 'ZZZZ', got: {:?}",
        err
    );
    // Confirm no panic occurred — the assert above already proves it (panics don't return Err).
}

/// AC: an empty paint channel hex produces zero strokes and no error.
///
/// Empty string → decode_paint_hex_state returns Ok(0) → state=0 → no layer created,
/// no stroke decode triggered (hex.len()=0 ≤ 2), paint_data=None.
#[test]
fn paint_channel_empty_hex_noop() {
    let vertices_xml = r#"          <vertex x="0" y="0" z="0" />
          <vertex x="1" y="0" z="0" />
          <vertex x="0" y="1" z="0" />"#;
    // Empty paint_seam attribute: state=0, no layer, no strokes.
    let triangle_xml = r#"          <triangle v1="0" v2="1" v3="2" paint_seam="" />"#;
    let f = threemf_custom_paint_file(vertices_xml, triangle_xml);
    let mesh = load_model(f.path()).expect("empty paint_seam hex must not cause an error");
    // state=0 → has_any_paint stays false → paint_data=None
    let stroke_count: usize = mesh
        .objects
        .iter()
        .filter_map(|o| o.paint_data.as_ref())
        .flat_map(|pd| pd.layers.iter())
        .map(|l| l.strokes.len())
        .sum();
    assert_eq!(
        stroke_count, 0,
        "empty hex must produce zero strokes across all layers"
    );
}

/// AC: a 3MF with none of the four paint attributes loads OK and has zero paint strokes.
///
/// Uses the synthetic threemf_cube_file() which has no paint_color / paint_supports /
/// paint_seam / paint_fuzzy_skin attributes on any triangle.
#[test]
fn threemf_no_paint_channels_no_strokes() {
    let f = threemf_cube_file();
    let mesh = load_model(f.path()).expect("unpainted 3MF must load without error");
    for obj in &mesh.objects {
        assert!(
            obj.paint_data.is_none(),
            "unpainted 3MF object must have paint_data=None; got: {:?}",
            obj.paint_data.as_ref().map(|pd| pd
                .layers
                .iter()
                .map(|l| &l.semantic)
                .collect::<Vec<_>>())
        );
    }
}

// ---------------------------------------------------------------------------
// Object-id reproducibility (regression, packet: basename-keyed object ids)
// ---------------------------------------------------------------------------

/// REGRESSION: object ids must be identical for the same model file loaded from
/// two DIFFERENT absolute directories.
///
/// Root cause this guards: `path_object_id` used to hash the **absolute path**
/// (`uuid5(NS_OID, "/abs/dir/cube.stl#0")`), so the id — and therefore the
/// `; object_height:<id> = <mm>` line emitted into shipped G-code — differed on
/// every machine and every checkout location. Committed goldens/baselines only
/// reproduced on the checkout that recorded them. The fix keys the id on the
/// **basename** (`uuid5(NS_OID, "cube.stl#0")`).
///
/// Against the old implementation this test FAILS: the two directories are
/// distinct absolute paths, so the ids differ.
#[test]
fn object_id_is_identical_across_different_absolute_directories() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir_a = root.path().join("checkout_a/nested/deeper");
    let dir_b = root.path().join("totally_different_b");
    std::fs::create_dir_all(&dir_a).expect("create dir a");
    std::fs::create_dir_all(&dir_b).expect("create dir b");

    // Byte-identical model file, same basename, two different absolute dirs.
    let mut stl_bytes = Vec::new();
    write_binary_stl_cube(&mut stl_bytes);
    let path_a = dir_a.join("cube.stl");
    let path_b = dir_b.join("cube.stl");
    std::fs::write(&path_a, &stl_bytes).expect("write a");
    std::fs::write(&path_b, &stl_bytes).expect("write b");

    assert_ne!(
        path_a.parent(),
        path_b.parent(),
        "test precondition: the two files must live in different absolute directories"
    );

    let mesh_a = load_model(&path_a).expect("load from dir a");
    let mesh_b = load_model(&path_b).expect("load from dir b");

    let ids_a: Vec<&str> = mesh_a.objects.iter().map(|o| o.id.as_str()).collect();
    let ids_b: Vec<&str> = mesh_b.objects.iter().map(|o| o.id.as_str()).collect();

    assert!(!ids_a.is_empty(), "fixture must yield at least one object");
    assert_eq!(
        ids_a,
        ids_b,
        "object ids must not depend on the absolute directory the model is loaded from \
         (they are emitted into shipped G-code as `; object_height:<id>`, so a \
         path-dependent id makes G-code irreproducible across machines).\n  \
         from {}: {ids_a:?}\n  from {}: {ids_b:?}",
        path_a.display(),
        path_b.display()
    );
}

/// The id is pinned to the exact basename+index derivation, so an accidental
/// change of the naming scheme (which would silently invalidate every committed
/// golden and every previously emitted G-code file) fails loudly here.
#[test]
fn object_id_is_the_documented_basename_uuid5() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut stl_bytes = Vec::new();
    write_binary_stl_cube(&mut stl_bytes);
    let path = dir.path().join("cube.stl");
    std::fs::write(&path, &stl_bytes).expect("write");

    // uuid5(X.500, "cube.stl#0") — computed from the documented rule. The
    // 16 bytes are the RFC 4122 §4.3 X.500 distinguished-name namespace; the
    // production local name `NS_OID` (and this baseline's old local name) is a
    // historical misnomer, not `Uuid::NAMESPACE_OID` (`6ba7b812-...`).
    const NS_X500: uuid::Uuid = uuid::Uuid::from_bytes([
        0x6b, 0xa7, 0xb8, 0x14, 0x9d, 0xad, 0x11, 0xd1, 0x80, 0xb4, 0x00, 0xc0, 0x4f, 0xd4, 0x30,
        0xc8,
    ]);
    let expected = uuid::Uuid::new_v5(&NS_X500, b"cube.stl#0").to_string();

    let mesh = load_model(&path).expect("load");
    assert_eq!(
        mesh.objects[0].id, expected,
        "object id must be uuid5(X.500, \"<basename>#<index>\")"
    );
}

/// Renaming the file DOES change the id — basename is the key, so this is the
/// intended, documented behaviour rather than an accident.
#[test]
fn object_id_differs_for_different_basenames() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut stl_bytes = Vec::new();
    write_binary_stl_cube(&mut stl_bytes);
    let cube = dir.path().join("cube.stl");
    let widget = dir.path().join("widget.stl");
    std::fs::write(&cube, &stl_bytes).expect("write cube");
    std::fs::write(&widget, &stl_bytes).expect("write widget");

    let id_cube = load_model(&cube).expect("load cube").objects[0].id.clone();
    let id_widget = load_model(&widget).expect("load widget").objects[0]
        .id
        .clone();
    assert_ne!(
        id_cube, id_widget,
        "distinct basenames must mint distinct object ids"
    );
}

// ---------------------------------------------------------------------------
// Basename-collision detection
// ---------------------------------------------------------------------------

/// Two DIFFERENT files sharing a basename in one job is a hard error naming both
/// full paths — ids are basename-derived, so silently colliding them would alias
/// two distinct objects onto one id.
#[test]
fn two_inputs_sharing_a_basename_are_a_hard_error() {
    let root = tempfile::tempdir().expect("tempdir");
    let dir_a = root.path().join("a");
    let dir_b = root.path().join("b");
    std::fs::create_dir_all(&dir_a).expect("create a");
    std::fs::create_dir_all(&dir_b).expect("create b");
    let path_a = dir_a.join("cube.stl");
    let path_b = dir_b.join("cube.stl");
    std::fs::write(&path_a, b"different contents a").expect("write a");
    std::fs::write(&path_b, b"different contents b").expect("write b");

    let err = slicer_model_io::check_basename_collisions(&[path_a.clone(), path_b.clone()])
        .expect_err("two distinct files sharing a basename must be rejected");

    match &err {
        ModelLoadError::DuplicateInputBasename {
            basename,
            first,
            second,
        } => {
            assert_eq!(basename, "cube.stl");
            assert_eq!(first, &path_a);
            assert_eq!(second, &path_b);
        }
        other => panic!("expected DuplicateInputBasename, got {other:?}"),
    }

    // The message must name BOTH full paths so the user can act on it.
    let msg = err.to_string();
    assert!(
        msg.contains(&path_a.display().to_string()) && msg.contains(&path_b.display().to_string()),
        "error message must name both full paths; got: {msg}"
    );
}

/// Distinct basenames in one job are accepted.
#[test]
fn distinct_basenames_are_accepted() {
    let root = tempfile::tempdir().expect("tempdir");
    let a = root.path().join("cube.stl");
    let b = root.path().join("widget.stl");
    std::fs::write(&a, b"a").expect("write a");
    std::fs::write(&b, b"b").expect("write b");
    slicer_model_io::check_basename_collisions(&[a, b])
        .expect("distinct basenames must be accepted");
}

/// The SAME file listed twice is not a collision — it denotes one input and
/// legitimately resolves to one id.
#[test]
fn same_path_repeated_is_not_a_collision() {
    let root = tempfile::tempdir().expect("tempdir");
    let a = root.path().join("cube.stl");
    std::fs::write(&a, b"a").expect("write a");
    slicer_model_io::check_basename_collisions(&[a.clone(), a])
        .expect("the same path repeated must not be reported as a collision");
}

// ---------------------------------------------------------------------------
// Packet 07 step 5: ModelLoadLimits / ModelLoadOptions / load_model_with_options
// ---------------------------------------------------------------------------

/// AC-N6: invalid limits are rejected with `ModelLoadError::InvalidLoadOptions`
/// whose display names the offending field and says the value is not
/// "unlimited" — and this happens BEFORE format detection, so a `.nope` path
/// still reports the options failure rather than the format error.
#[test]
fn invalid_load_options_are_rejected() {
    let nope = PathBuf::from("/nonexistent/model.nope");
    let cube = binary_stl_cube_file();

    let cases: [(&str, ModelLoadLimits); 4] = [
        (
            "max_3mf_member_bytes",
            ModelLoadLimits {
                max_3mf_member_bytes: 0,
                ..Default::default()
            },
        ),
        (
            "max_3mf_member_bytes",
            ModelLoadLimits {
                max_3mf_member_bytes: usize::MAX,
                ..Default::default()
            },
        ),
        (
            "max_3mf_total_bytes",
            ModelLoadLimits {
                max_3mf_total_bytes: 0,
                ..Default::default()
            },
        ),
        (
            "max_3mf_total_bytes",
            ModelLoadLimits {
                max_3mf_total_bytes: usize::MAX,
                ..Default::default()
            },
        ),
    ];

    for (field, limits) in cases {
        let options = ModelLoadOptions { limits };
        // A real cube path and an unknown-extension path both report the
        // options failure: the limits are validated before format detection
        // and before the file is opened.
        for path in [cube.path().to_path_buf(), nope.clone()] {
            let err = load_model_with_options(&path, &options).unwrap_err();
            assert!(
                matches!(err, ModelLoadError::InvalidLoadOptions { .. }),
                "{field} on {path:?}: expected InvalidLoadOptions, got {err:?}"
            );
            let msg = err.to_string();
            assert!(
                msg.contains(field),
                "{field}: display must name the offending field, got: {msg}"
            );
            assert!(
                msg.contains("unlimited"),
                "{field}: display must say the value is not 'unlimited', got: {msg}"
            );
        }
    }

    // Negative control: with VALID (default) options the same `.nope` path
    // reaches format detection and reports the unsupported extension — the
    // options check precedes detection but does not mask its errors.
    let err = load_model_with_options(&nope, &ModelLoadOptions::default()).unwrap_err();
    assert!(
        matches!(err, ModelLoadError::UnsupportedFormat(_)),
        "valid options must still reach format detection, got {err:?}"
    );
}

/// AC-N9: `load_model` (default limits) produces byte-identical MeshIR for the
/// three cube fixtures — same object count, vertex counts, index tables,
/// build_volume and per-object world_z_extent — and is exactly
/// `load_model_with_options` with default options (the delegation pin).
///
/// The expected index tables are pinned literals: the 3MF table is the XML
/// document order, and the STL/OBJ tables are the loaders' deterministic
/// first-seen dedup order, so any loader change that reorders them fails here.
#[test]
fn load_model_with_default_limits_preserves_cube_fixture_mesh_ir() {
    let stl_obj_table: &[u32] = &[
        0, 1, 2, 0, 3, 1, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 2, 1, 6, 2, 6, 5, 0, 2, 5, 0, 5, 4,
        3, 7, 6, 3, 6, 1,
    ];
    let threemf_table: &[u32] = &[
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5, 4,
        3, 7, 6, 3, 6, 2,
    ];
    let cases: [(&str, NamedTempFile, &[u32]); 3] = [
        ("stl", binary_stl_cube_file(), stl_obj_table),
        ("obj", obj_cube_file(), stl_obj_table),
        ("3mf", threemf_cube_file(), threemf_table),
    ];

    for (label, f, expected_indices) in cases {
        let via_entry =
            load_model(f.path()).unwrap_or_else(|e| panic!("{label}: load_model failed: {e}"));
        let via_options = load_model_with_options(f.path(), &ModelLoadOptions::default())
            .unwrap_or_else(|e| panic!("{label}: load_model_with_options failed: {e}"));
        assert_eq!(
            via_entry, via_options,
            "{label}: load_model must equal load_model_with_options with default options"
        );

        assert_eq!(via_entry.objects.len(), 1, "{label}: object count");
        let obj = &via_entry.objects[0];
        assert_eq!(obj.mesh.vertices.len(), 8, "{label}: vertex count");
        assert_eq!(obj.mesh.indices.len(), 36, "{label}: index count");
        assert_eq!(
            obj.mesh.indices.as_slice(),
            expected_indices,
            "{label}: index table must be unchanged"
        );
        assert_eq!(
            via_entry.build_volume,
            BoundingBox3 {
                min: Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                max: Point3 {
                    x: 1.0,
                    y: 1.0,
                    z: 1.0,
                },
            },
            "{label}: build_volume must be unchanged"
        );
        assert_eq!(
            obj.world_z_extent,
            Some((0.0, 1.0)),
            "{label}: world_z_extent must be unchanged"
        );
    }
}
