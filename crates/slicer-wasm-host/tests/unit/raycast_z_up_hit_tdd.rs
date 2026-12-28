//! AC-5 (packet `orca-feature-gaps_74`): `raycast-z-up-hit` /
//! `raycast-z-up-hit-batch` across all host-service worlds.

#![allow(missing_docs)]

use crate::common::{
    assert_close, build_volume, ctx_with_mesh, identity_transform, mesh_fixture, point3, semver,
};
use slicer_ir::{IndexedTriangleSet, MeshIR, ObjectConfig, ObjectMesh};
use slicer_wasm_host::host::{
    finalization_layer::slicer::common::host_services as fhs,
    layer::slicer::common::host_services as lhs,
    postpass_gcode::slicer::common::host_services as pphs,
    prepass::slicer::common::host_services as phs,
};

fn custom_object(id: &str, vertices: Vec<slicer_ir::Point3>, indices: Vec<u32>) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet { vertices, indices },
        transform: identity_transform(),
        config: ObjectConfig {
            data: std::collections::HashMap::new(),
        },
        ..Default::default()
    }
}

/// A 45-degree ramp: plane `z = x` over `x, y in [0, 10]`. Unit normal
/// `(±sin 45°, 0, cos 45°)` up to winding sign; `|n.z| = cos 45°`.
fn ramp_object(id: &str) -> ObjectMesh {
    custom_object(
        id,
        vec![
            point3(0.0, 0.0, 0.0),
            point3(10.0, 0.0, 10.0),
            point3(10.0, 10.0, 10.0),
            point3(0.0, 10.0, 0.0),
        ],
        vec![0, 1, 2, 0, 2, 3],
    )
}

/// Two horizontal plates at z = 2 and z = 6 (upward-facing normals).
fn two_plate_object(id: &str) -> ObjectMesh {
    custom_object(
        id,
        vec![
            point3(0.0, 0.0, 2.0),
            point3(10.0, 0.0, 2.0),
            point3(10.0, 10.0, 2.0),
            point3(0.0, 10.0, 2.0),
            point3(0.0, 0.0, 6.0),
            point3(10.0, 0.0, 6.0),
            point3(10.0, 10.0, 6.0),
            point3(0.0, 10.0, 6.0),
        ],
        vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
    )
}

fn fixture_mesh() -> std::sync::Arc<MeshIR> {
    let _ = (build_volume(), semver());
    mesh_fixture(vec![ramp_object("ramp"), two_plate_object("plates")])
}

fn assert_ramp_hit(hit: Option<lhs::RaycastHit>, label: &str) {
    let hit = hit.unwrap_or_else(|| panic!("{label}: ramp raycast should hit"));
    assert_close(hit.distance, 5.0, &format!("{label}: distance"));
    assert_close(
        hit.normal.z.abs(),
        (45.0_f64).to_radians().cos() as f32,
        &format!("{label}: |normal.z|"),
    );
    assert_close(hit.normal.y, 0.0, &format!("{label}: normal.y"));
    let mag =
        (hit.normal.x * hit.normal.x + hit.normal.y * hit.normal.y + hit.normal.z * hit.normal.z)
            .sqrt();
    assert_close(mag, 1.0, &format!("{label}: unit normal length"));
}

#[test]
fn raycast_z_up_hit_ramp_distance_and_normal_across_all_worlds() {
    let mesh = fixture_mesh();
    let mut layer_ctx = ctx_with_mesh("raycast-up.layer", mesh.clone());
    let mut prepass_ctx = ctx_with_mesh("raycast-up.prepass", mesh.clone());
    let mut finalization_ctx = ctx_with_mesh("raycast-up.finalization", mesh.clone());
    let mut postpass_ctx = ctx_with_mesh("raycast-up.postpass", mesh);

    let layer = lhs::Host::raycast_z_up_hit(&mut layer_ctx, "ramp".to_string(), 5.0, 5.0, 0.0)
        .expect("layer raycast");
    let prepass = phs::Host::raycast_z_up_hit(&mut prepass_ctx, "ramp".to_string(), 5.0, 5.0, 0.0)
        .expect("prepass raycast");
    let finalization =
        fhs::Host::raycast_z_up_hit(&mut finalization_ctx, "ramp".to_string(), 5.0, 5.0, 0.0)
            .expect("finalization raycast");
    let postpass =
        pphs::Host::raycast_z_up_hit(&mut postpass_ctx, "ramp".to_string(), 5.0, 5.0, 0.0)
            .expect("postpass raycast");

    assert_ramp_hit(layer, "layer");
    assert_ramp_hit(prepass, "prepass");
    assert_ramp_hit(finalization, "finalization");
    assert_ramp_hit(postpass, "postpass");
}

#[test]
fn raycast_z_up_hit_selects_nearest_and_misses_above_mesh() {
    let mesh = fixture_mesh();
    let mut layer_ctx = ctx_with_mesh("raycast-up.nearest", mesh.clone());
    let nearest = lhs::Host::raycast_z_up_hit(&mut layer_ctx, "plates".to_string(), 5.0, 5.0, 0.0)
        .expect("nearest raycast")
        .expect("lower plate should hit");
    assert_close(nearest.distance, 2.0, "nearest hit distance");
    assert_close(nearest.normal.z, 1.0, "upward plate normal");

    let miss = lhs::Host::raycast_z_up_hit(&mut layer_ctx, "plates".to_string(), 5.0, 5.0, 10.0)
        .expect("miss raycast");
    assert!(miss.is_none(), "ray above the mesh must return none");
}

#[test]
fn raycast_z_up_hit_batch_matches_singular_in_input_order() {
    let mesh = fixture_mesh();
    let requests = vec![
        ("ramp", 5.0, 5.0, 0.0),
        ("plates", 5.0, 5.0, 0.0),
        ("plates", 5.0, 5.0, 10.0),
        ("ramp", 2.0, 3.0, 0.0),
        ("plates", 5.0, 5.0, 3.0),
    ];

    let mut layer_ctx = ctx_with_mesh("raycast-up.batch.layer", mesh.clone());
    let singular: Vec<Option<lhs::RaycastHit>> = requests
        .iter()
        .map(|(id, x, y, z)| {
            lhs::Host::raycast_z_up_hit(&mut layer_ctx, (*id).to_string(), *x, *y, *z)
                .expect("singular call")
        })
        .collect();
    let batch_requests: Vec<lhs::RaycastRequest> = requests
        .iter()
        .map(|(id, x, y, z)| lhs::RaycastRequest {
            object_id: (*id).to_string(),
            x: *x,
            y: *y,
            start_z: *z,
        })
        .collect();
    let batch = lhs::Host::raycast_z_up_hit_batch(&mut layer_ctx, batch_requests.clone())
        .expect("layer batch call");
    assert_eq!(batch.len(), singular.len(), "batch length matches input");
    for (index, (expected, actual)) in singular.iter().zip(batch.iter()).enumerate() {
        match (expected, actual) {
            (Some(e), Some(a)) => {
                assert_close(
                    a.distance,
                    e.distance,
                    &format!("layer batch[{index}] distance"),
                );
                assert_close(a.normal.x, e.normal.x, &format!("layer batch[{index}] nx"));
                assert_close(a.normal.y, e.normal.y, &format!("layer batch[{index}] ny"));
                assert_close(a.normal.z, e.normal.z, &format!("layer batch[{index}] nz"));
            }
            (None, None) => {}
            _ => panic!("layer batch[{index}] hit/miss mismatch"),
        }
    }

    // Every world's batch form agrees element-for-element with the singular
    // results in input order (worlds wrap the same shared `hs::Host` impl).
    let mut prepass_ctx = ctx_with_mesh("raycast-up.batch.prepass", mesh.clone());
    let prepass = phs::Host::raycast_z_up_hit_batch(
        &mut prepass_ctx,
        requests
            .iter()
            .map(|(id, x, y, z)| phs::RaycastRequest {
                object_id: (*id).to_string(),
                x: *x,
                y: *y,
                start_z: *z,
            })
            .collect(),
    )
    .expect("prepass batch");
    assert_eq!(prepass.len(), batch.len());
    for (index, (a, b)) in batch.iter().zip(prepass.iter()).enumerate() {
        assert_eq!(
            a.is_some(),
            b.is_some(),
            "prepass batch[{index}] hit parity"
        );
        if let (Some(a), Some(b)) = (a, b) {
            assert_close(b.distance, a.distance, &format!("prepass batch[{index}]"));
        }
    }

    let mut fin_ctx = ctx_with_mesh("raycast-up.batch.fin", mesh.clone());
    let fin = fhs::Host::raycast_z_up_hit_batch(
        &mut fin_ctx,
        requests
            .iter()
            .map(|(id, x, y, z)| fhs::RaycastRequest {
                object_id: (*id).to_string(),
                x: *x,
                y: *y,
                start_z: *z,
            })
            .collect(),
    )
    .expect("finalization batch");
    assert_eq!(fin.len(), batch.len());
    for (index, (a, b)) in batch.iter().zip(fin.iter()).enumerate() {
        assert_eq!(
            a.is_some(),
            b.is_some(),
            "finalization batch[{index}] parity"
        );
        if let (Some(a), Some(b)) = (a, b) {
            assert_close(
                b.distance,
                a.distance,
                &format!("finalization batch[{index}]"),
            );
        }
    }

    let mut post_ctx = ctx_with_mesh("raycast-up.batch.post", mesh);
    let post = pphs::Host::raycast_z_up_hit_batch(
        &mut post_ctx,
        requests
            .iter()
            .map(|(id, x, y, z)| pphs::RaycastRequest {
                object_id: (*id).to_string(),
                x: *x,
                y: *y,
                start_z: *z,
            })
            .collect(),
    )
    .expect("postpass batch");
    assert_eq!(post.len(), batch.len());
    for (index, (a, b)) in batch.iter().zip(post.iter()).enumerate() {
        assert_eq!(a.is_some(), b.is_some(), "postpass batch[{index}] parity");
        if let (Some(a), Some(b)) = (a, b) {
            assert_close(b.distance, a.distance, &format!("postpass batch[{index}]"));
        }
    }
}
