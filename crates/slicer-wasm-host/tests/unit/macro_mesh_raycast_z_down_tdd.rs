//! Macro-path `raycast_z_down` scenarios backed by real meshes.
//!
//! These tests install a `MeshIR` through `crate::common::ctx_with_mesh` and
//! assert exact world-space Z values, so a raycast defect cannot pass by
//! returning `None` or a local-space coordinate.

#![allow(missing_docs)]

use crate::common::{
    assert_close, ctx_with_mesh, flat_plate_object, identity_transform, mesh_fixture,
    sloped_triangle_object,
};
use slicer_wasm_host::host::layer::slicer::common::host_services as hs;

#[test]
fn raycast_z_down_sloped_surface_interpolates_z() {
    let mesh = mesh_fixture(vec![sloped_triangle_object("slope", identity_transform())]);
    let mut ctx = ctx_with_mesh("macro.raycast.slope", mesh);

    let hit_z = hs::Host::raycast_z_down(&mut ctx, "slope".to_string(), 2.0, 5.0, 20.0)
        .expect("sloped raycast should not error")
        .expect("sloped raycast should hit the triangle");

    assert_close(hit_z, 5.0, "sloped world_z");
}

#[test]
fn raycast_z_down_multi_object_scopes_hit_to_requested_object() {
    let mesh = mesh_fixture(vec![
        flat_plate_object("plate-bottom", 0.0, identity_transform()),
        flat_plate_object("plate-top", 10.0, identity_transform()),
    ]);
    let mut ctx = ctx_with_mesh("macro.raycast.multi", mesh);

    let bottom_z = hs::Host::raycast_z_down(&mut ctx, "plate-bottom".to_string(), 5.0, 5.0, 50.0)
        .expect("bottom raycast should not error")
        .expect("bottom raycast should hit its own plate");
    let top_z = hs::Host::raycast_z_down(&mut ctx, "plate-top".to_string(), 5.0, 5.0, 50.0)
        .expect("top raycast should not error")
        .expect("top raycast should hit its own plate");

    assert_close(bottom_z, 0.0, "bottom plate world_z");
    assert_close(top_z, 10.0, "top plate world_z");
}

#[test]
fn raycast_z_down_start_at_surface_returns_surface_z() {
    let mesh = mesh_fixture(vec![flat_plate_object("plate", 0.0, identity_transform())]);
    let mut ctx = ctx_with_mesh("macro.raycast.start-at-surface", mesh);

    // `raycast_z_down_against` accepts hits within MESH_QUERY_EPSILON of the
    // start plane (`hit_z <= start_z + MESH_QUERY_EPSILON`), so a ray starting
    // exactly on the surface still returns it. The below-surface contrast is
    // pinned by `raycast_z_down_miss_tdd::raycast_miss_returns_none_across_all_worlds`.
    let hit_z = hs::Host::raycast_z_down(&mut ctx, "plate".to_string(), 5.0, 5.0, 0.0)
        .expect("surface raycast should not error")
        .expect("surface raycast should hit at the inclusive epsilon boundary");

    assert_close(hit_z, 0.0, "start-at-surface world_z");
}
