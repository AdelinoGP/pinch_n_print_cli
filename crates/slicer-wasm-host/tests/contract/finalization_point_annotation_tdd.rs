//! Packet 62 AC-3: the WASM-path point-annotation relay
//! (`finalization-output-builder.push-point-annotation` +
//! `apply_finalization_pushes`) produces the same
//! `LayerCollectionIR.point_annotations` as the native SDK builder.
#![allow(missing_docs)]

use slicer_ir::{
    EntityPointAnnotation, ExtrusionPath3D, ExtrusionRole, LayerAnnotationKind, LayerCollectionIR,
    Point3WithWidth, PrintEntity,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};
use slicer_sdk::traits::FinalizationOutputBuilder;
use slicer_wasm_host::host::finalization_types as fm;
use slicer_wasm_host::host::{FinalizationBuilderPush, HostExecutionContextBuilder};

fn sample_layer() -> LayerCollectionIR {
    let path = ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                ..Default::default()
            },
            Point3WithWidth {
                x: 1.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                ..Default::default()
            },
            Point3WithWidth {
                x: 2.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(ExtrusionRole::OuterWall)
    };
    LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![PrintEntity {
            entity_id: 7,
            path,
            ..print_entity_base(ExtrusionRole::OuterWall)
        }],
        ..Default::default()
    }
}

fn push_and_drain(
    ctx: &mut slicer_wasm_host::host::HostExecutionContext,
    builder_rep: u32,
) -> Vec<FinalizationBuilderPush> {
    let drop_handle =
        wasmtime::component::Resource::<fm::FinalizationOutputBuilder>::new_own(builder_rep);
    <slicer_wasm_host::host::HostExecutionContext as fm::HostFinalizationOutputBuilder>::drop(
        ctx,
        drop_handle,
    )
    .expect("builder drop must not trap");
    ctx.drain_finalization_output_builder()
}

#[test]
fn finalization_point_annotation_wasm_host_path_matches_native() {
    let mut ctx = HostExecutionContextBuilder::new("packet62-point-annotation", 0.0, 0.2)
        .build()
        .with_finalization_ir_writes(&["LayerCollectionIR.point_annotations".into()]);
    let handle = ctx
        .push_finalization_output_builder()
        .expect("push_finalization_output_builder");
    let rep = handle.rep();

    for (layer, entity_id, point_index, kind) in [
        (
            0u32,
            7u64,
            1u32,
            fm::AnnotationKind::Raw("M106 S255".to_string()),
        ),
        (0, 7, 2, fm::AnnotationKind::Comment("mid-path".to_string())),
    ] {
        let result = <slicer_wasm_host::host::HostExecutionContext
            as fm::HostFinalizationOutputBuilder>::push_point_annotation(
            &mut ctx,
            wasmtime::component::Resource::new_borrow(rep),
            layer,
            entity_id,
            point_index,
            kind,
        )
        .expect("wasmtime call must not trap");
        result.expect("push-point-annotation must be accepted");
    }
    assert_eq!(
        ctx.runtime_writes(),
        &[
            "LayerCollectionIR.point_annotations",
            "LayerCollectionIR.point_annotations"
        ]
    );
    let pushes = push_and_drain(&mut ctx, rep);
    assert_eq!(pushes.len(), 2);

    // WASM path: drain the guest pushes through apply_finalization_pushes.
    let mut wasm_layers = vec![sample_layer()];
    let stage: slicer_ir::StageId = "PostPass::LayerFinalization".to_string();
    slicer_wasm_host::dispatch::apply_finalization_pushes(
        &stage,
        "com.test.point-annotation",
        pushes,
        &mut wasm_layers,
    )
    .expect("apply_finalization_pushes must succeed");

    // Native path: the SDK builder's apply_to.
    let mut native_layers = vec![sample_layer()];
    let mut native_builder = FinalizationOutputBuilder::new();
    native_builder
        .push_point_annotation(0, 7, 1, LayerAnnotationKind::Raw("M106 S255".to_string()))
        .expect("record");
    native_builder
        .push_point_annotation(
            0,
            7,
            2,
            LayerAnnotationKind::Comment("mid-path".to_string()),
        )
        .expect("record");
    native_builder
        .apply_to(&mut native_layers)
        .expect("native apply_to");

    assert_eq!(
        wasm_layers[0].point_annotations, native_layers[0].point_annotations,
        "wasm transport and native builder must produce identical point_annotations"
    );
    assert_eq!(
        wasm_layers[0].point_annotations,
        vec![
            EntityPointAnnotation {
                entity_id: 7,
                point_index: 1,
                kind: LayerAnnotationKind::Raw("M106 S255".to_string()),
            },
            EntityPointAnnotation {
                entity_id: 7,
                point_index: 2,
                kind: LayerAnnotationKind::Comment("mid-path".to_string()),
            },
        ]
    );
}

/// The host rejects a point annotation unless `LayerCollectionIR.point_annotations`
/// is declared in the module's `[ir-access].writes`.
#[test]
fn finalization_point_annotation_requires_exact_write_permission() {
    for writes in [
        vec![],
        vec!["LayerCollectionIR.annotations".to_string()],
        vec!["LayerCollectionIR".to_string()],
    ] {
        let mut ctx = HostExecutionContextBuilder::new("packet62-denial", 0.0, 0.2)
            .build()
            .with_finalization_ir_writes(&writes);
        let handle = ctx
            .push_finalization_output_builder()
            .expect("push_finalization_output_builder");
        let rep = handle.rep();
        let error = <slicer_wasm_host::host::HostExecutionContext
            as fm::HostFinalizationOutputBuilder>::push_point_annotation(
            &mut ctx,
            wasmtime::component::Resource::new_borrow(rep),
            0,
            7,
            1,
            fm::AnnotationKind::Raw("M106 S255".to_string()),
        )
        .expect("contract denial is a typed error")
        .expect_err("exact permission required");
        assert!(error.contains("LayerCollectionIR.point_annotations"));
        assert!(ctx.runtime_writes().is_empty());
        assert!(push_and_drain(&mut ctx, rep).is_empty());
    }
}
