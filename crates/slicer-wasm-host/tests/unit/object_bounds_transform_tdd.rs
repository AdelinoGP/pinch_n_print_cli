//! TDD coverage for `object_bounds` transform-aware semantics across every host-service world.
//!
//! Verification: `cargo test -p slicer-runtime --test object_bounds_transform_tdd -- --nocapture`

#![allow(missing_docs)]

use crate::common::{
    assert_close, ctx_with_mesh, flat_plate_object, mesh_fixture, translation_transform,
};
use slicer_wasm_host::host::{
    finalization_layer::slicer::common::host_services as fhs,
    layer::slicer::common::host_services as lhs,
    postpass_gcode::slicer::common::host_services as pphs,
    prepass::slicer::common::host_services as phs,
};

#[test]
fn object_bounds_returns_world_transform_bounds_across_all_worlds() {
    let mesh = mesh_fixture(vec![flat_plate_object(
        "plate",
        0.0,
        translation_transform(5.0, 7.0, 10.0),
    )]);

    let mut layer_ctx = ctx_with_mesh("mesh-query.layer.bounds", mesh.clone());
    let mut prepass_ctx = ctx_with_mesh("mesh-query.prepass.bounds", mesh.clone());
    let mut finalization_ctx = ctx_with_mesh("mesh-query.finalization.bounds", mesh.clone());
    let mut postpass_ctx = ctx_with_mesh("mesh-query.postpass.bounds", mesh.clone());

    let layer_bounds = lhs::Host::object_bounds(&mut layer_ctx, "plate".to_string())
        .expect("layer object_bounds should not error");
    let prepass_bounds = phs::Host::object_bounds(&mut prepass_ctx, "plate".to_string())
        .expect("prepass object_bounds should not error");
    let finalization_bounds = fhs::Host::object_bounds(&mut finalization_ctx, "plate".to_string())
        .expect("finalization object_bounds should not error");
    let postpass_bounds = pphs::Host::object_bounds(&mut postpass_ctx, "plate".to_string())
        .expect("postpass object_bounds should not error");

    for (label, min_x, min_y, min_z, max_x, max_y, max_z) in [
        (
            "layer",
            layer_bounds.min.x,
            layer_bounds.min.y,
            layer_bounds.min.z,
            layer_bounds.max.x,
            layer_bounds.max.y,
            layer_bounds.max.z,
        ),
        (
            "prepass",
            prepass_bounds.min.x,
            prepass_bounds.min.y,
            prepass_bounds.min.z,
            prepass_bounds.max.x,
            prepass_bounds.max.y,
            prepass_bounds.max.z,
        ),
        (
            "finalization",
            finalization_bounds.min.x,
            finalization_bounds.min.y,
            finalization_bounds.min.z,
            finalization_bounds.max.x,
            finalization_bounds.max.y,
            finalization_bounds.max.z,
        ),
        (
            "postpass",
            postpass_bounds.min.x,
            postpass_bounds.min.y,
            postpass_bounds.min.z,
            postpass_bounds.max.x,
            postpass_bounds.max.y,
            postpass_bounds.max.z,
        ),
    ] {
        assert_close(min_x, 5.0, &format!("{label} min.x"));
        assert_close(min_y, 7.0, &format!("{label} min.y"));
        assert_close(min_z, 10.0, &format!("{label} min.z"));
        assert_close(max_x, 15.0, &format!("{label} max.x"));
        assert_close(max_y, 17.0, &format!("{label} max.y"));
        assert_close(max_z, 10.0, &format!("{label} max.z"));
    }
}

/// AC-5 differential leg (packet rust-audit-remediation_10 step 2): the same
/// `flat_plate_object` built with the legacy `Transform3d { matrix: [0.0; 16] }`
/// and with `Transform3d::IDENTITY` must yield equal, non-degenerate
/// `Host::object_bounds` values in all four worlds (lhs, phs, fhs, pphs), so
/// an error or an empty object cannot pass. `transform_mesh_point` and
/// `object_bounds_against` are `pub(crate)`, so the leg drives the four
/// host-service worlds.
#[test]
fn object_bounds_zero_transform_equals_identity_across_all_worlds() {
    use slicer_ir::Transform3d;

    let zero_mesh = mesh_fixture(vec![flat_plate_object(
        "plate",
        3.0,
        Transform3d { matrix: [0.0; 16] },
    )]);
    let identity_mesh = mesh_fixture(vec![flat_plate_object("plate", 3.0, Transform3d::IDENTITY)]);

    let mut zero_layer_ctx = ctx_with_mesh("mesh-query.layer.bounds-zero", zero_mesh.clone());
    let mut zero_prepass_ctx = ctx_with_mesh("mesh-query.prepass.bounds-zero", zero_mesh.clone());
    let mut zero_finalization_ctx =
        ctx_with_mesh("mesh-query.finalization.bounds-zero", zero_mesh.clone());
    let mut zero_postpass_ctx = ctx_with_mesh("mesh-query.postpass.bounds-zero", zero_mesh);
    let mut identity_layer_ctx =
        ctx_with_mesh("mesh-query.layer.bounds-identity", identity_mesh.clone());
    let mut identity_prepass_ctx =
        ctx_with_mesh("mesh-query.prepass.bounds-identity", identity_mesh.clone());
    let mut identity_finalization_ctx = ctx_with_mesh(
        "mesh-query.finalization.bounds-identity",
        identity_mesh.clone(),
    );
    let mut identity_postpass_ctx =
        ctx_with_mesh("mesh-query.postpass.bounds-identity", identity_mesh);

    let zero_layer = lhs::Host::object_bounds(&mut zero_layer_ctx, "plate".to_string())
        .expect("layer object_bounds should not error for the zero matrix");
    let zero_prepass = phs::Host::object_bounds(&mut zero_prepass_ctx, "plate".to_string())
        .expect("prepass object_bounds should not error for the zero matrix");
    let zero_finalization =
        fhs::Host::object_bounds(&mut zero_finalization_ctx, "plate".to_string())
            .expect("finalization object_bounds should not error for the zero matrix");
    let zero_postpass = pphs::Host::object_bounds(&mut zero_postpass_ctx, "plate".to_string())
        .expect("postpass object_bounds should not error for the zero matrix");
    let identity_layer = lhs::Host::object_bounds(&mut identity_layer_ctx, "plate".to_string())
        .expect("layer object_bounds should not error for the identity diagonal");
    let identity_prepass = phs::Host::object_bounds(&mut identity_prepass_ctx, "plate".to_string())
        .expect("prepass object_bounds should not error for the identity diagonal");
    let identity_finalization =
        fhs::Host::object_bounds(&mut identity_finalization_ctx, "plate".to_string())
            .expect("finalization object_bounds should not error for the identity diagonal");
    let identity_postpass =
        pphs::Host::object_bounds(&mut identity_postpass_ctx, "plate".to_string())
            .expect("postpass object_bounds should not error for the identity diagonal");

    for (label, zero_bounds, identity_bounds) in [
        ("layer", zero_layer, identity_layer),
        ("prepass", zero_prepass, identity_prepass),
        ("finalization", zero_finalization, identity_finalization),
        ("postpass", zero_postpass, identity_postpass),
    ] {
        // The bindgen `host::BoundingBox3` carries no `PartialEq`, so the
        // equality is asserted field by field.
        for (field, zero_value, identity_value) in [
            ("min.x", zero_bounds.min.x, identity_bounds.min.x),
            ("min.y", zero_bounds.min.y, identity_bounds.min.y),
            ("min.z", zero_bounds.min.z, identity_bounds.min.z),
            ("max.x", zero_bounds.max.x, identity_bounds.max.x),
            ("max.y", zero_bounds.max.y, identity_bounds.max.y),
            ("max.z", zero_bounds.max.z, identity_bounds.max.z),
        ] {
            assert_eq!(
                zero_value, identity_value,
                "{label} {field}: zero matrix and identity diagonal must give equal object_bounds"
            );
        }
        assert!(
            zero_bounds.min.x < zero_bounds.max.x && zero_bounds.min.y < zero_bounds.max.y,
            "{label}: bounds must be non-degenerate so an error or empty object cannot pass, got {zero_bounds:?}"
        );
        // The flat plate spans x 0..10, y 0..10 at local z = 3.0; under the
        // identity convention (either spelling) the world bounds are the raw
        // vertex bounds, so a collapse to the origin would fail here.
        assert_close(zero_bounds.min.x, 0.0, &format!("{label} min.x"));
        assert_close(zero_bounds.min.y, 0.0, &format!("{label} min.y"));
        assert_close(zero_bounds.min.z, 3.0, &format!("{label} min.z"));
        assert_close(zero_bounds.max.x, 10.0, &format!("{label} max.x"));
        assert_close(zero_bounds.max.y, 10.0, &format!("{label} max.y"));
        assert_close(zero_bounds.max.z, 3.0, &format!("{label} max.z"));
    }
}
