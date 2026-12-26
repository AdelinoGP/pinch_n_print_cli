//! AC-10 (first half): `NativeMeshSource` answers the SDK mesh queries from
//! `MeshIR`, and `install_mesh_source_guard` scopes the install.

#![allow(missing_docs)]

use std::sync::Arc;

use slicer_ir::{BoundingBox3, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, Transform3d};
use slicer_sdk::host::{object_bounds, MeshSource};
use slicer_wasm_host::NativeMeshSource;

fn translated_cube_mesh() -> Arc<MeshIR> {
    // 10 x 10 x 5 mm cube translated to (40, 60, 0) by its object transform.
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 10.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 10.0,
            y: 10.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 10.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 5.0,
        },
        Point3 {
            x: 10.0,
            y: 0.0,
            z: 5.0,
        },
        Point3 {
            x: 10.0,
            y: 10.0,
            z: 5.0,
        },
        Point3 {
            x: 0.0,
            y: 10.0,
            z: 5.0,
        },
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, // bottom
        4, 5, 6, 4, 6, 7, // top
        0, 1, 5, 0, 5, 4, // front
        1, 2, 6, 1, 6, 5, // right
        2, 3, 7, 2, 7, 6, // back
        3, 0, 4, 3, 4, 7, // left
    ];
    let mut matrix = Transform3d::IDENTITY.matrix;
    matrix[12] = 40.0;
    matrix[13] = 60.0;
    matrix[14] = 0.0;
    Arc::new(MeshIR {
        objects: vec![ObjectMesh {
            id: "cube".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d { matrix },
            ..Default::default()
        }],
        ..Default::default()
    })
}

#[test]
fn native_mesh_source_object_bounds_is_hand_derived() {
    let mesh = translated_cube_mesh();
    let source = NativeMeshSource {
        mesh: Arc::clone(&mesh),
    };
    let bounds = source.object_bounds("cube").expect("cube bounds");
    assert_eq!(
        bounds,
        BoundingBox3 {
            min: Point3 {
                x: 40.0,
                y: 60.0,
                z: 0.0
            },
            max: Point3 {
                x: 50.0,
                y: 70.0,
                z: 5.0
            },
        }
    );
    assert!(source.object_bounds("unknown-object").is_none());
}

#[test]
fn install_mesh_source_guard_scopes_and_restores_the_install() {
    // No source installed on this fresh test thread.
    assert!(object_bounds("cube").is_err());
    {
        let guard = slicer_sdk::host::install_mesh_source_guard(Box::new(NativeMeshSource {
            mesh: translated_cube_mesh(),
        }));
        let bounds = object_bounds("cube").expect("guard installs NativeMeshSource");
        assert_eq!(bounds.min.x, 40.0);
        assert_eq!(bounds.max.y, 70.0);
        drop(guard);
    }
    let err = object_bounds("cube").expect_err("guard drop restores HostUnavailable");
    assert_eq!(err.service, "object_bounds");

    // Restoration also holds on unwind.
    let panicked = std::panic::catch_unwind(|| {
        let _guard = slicer_sdk::host::install_mesh_source_guard(Box::new(NativeMeshSource {
            mesh: translated_cube_mesh(),
        }));
        panic!("unwind witness");
    });
    assert!(panicked.is_err());
    assert!(object_bounds("cube").is_err());
}
