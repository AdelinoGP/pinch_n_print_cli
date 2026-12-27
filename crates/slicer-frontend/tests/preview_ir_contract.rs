//! Serialization and toolpath-buffer contracts for `preview-ir` `1.0.0`.

use slicer_frontend::{
    CompatProfile, CustomRoleDefinition, PreviewIrDoc, PreviewMarker, PreviewOverlay,
    PreviewPolygon, PreviewPolyline, PreviewVolume, SliceRequest, SliceResponse,
    PREVIEW_IR_VERSION,
};
use slicer_ir::{
    ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey,
};

fn entity(id: u64, role: ExtrusionRole, z: f32, tool_index: u32) -> PrintEntity {
    let points = vec![
        Point3WithWidth {
            x: 1.0,
            y: 2.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
        Point3WithWidth {
            x: 3.0,
            y: 4.0,
            z,
            width: 0.6,
            flow_factor: 1.0,
            ..Default::default()
        },
    ];
    // exhaustive: ExtrusionPath3D has no Default and this fixture pins every field.
    let path = ExtrusionPath3D {
        points,
        role: role.clone(),
        speed_factor: 1.25,
        tool_index: Some(tool_index),
        order_lock: None,
    };
    // exhaustive: PrintEntity has no Default and this fixture pins every field.
    PrintEntity {
        entity_id: id,
        path,
        role,
        region_key: RegionKey::default(),
        topo_order: id as u32,
        tool_index,
    }
}

fn layers() -> Vec<LayerCollectionIR> {
    vec![
        LayerCollectionIR {
            global_layer_index: 4,
            z: 0.2,
            ordered_entities: vec![entity(
                1,
                ExtrusionRole::Custom("draft_wall".to_string()),
                0.2,
                2,
            )],
            ..Default::default()
        },
        LayerCollectionIR {
            global_layer_index: 5,
            z: 0.35,
            ordered_entities: vec![entity(1, ExtrusionRole::OuterWall, 0.35, 0)],
            ..Default::default()
        },
    ]
}

fn role() -> CustomRoleDefinition {
    CustomRoleDefinition {
        id: "draft_wall".to_string(),
        label: "Draft wall".to_string(),
        rgb: [9, 8, 7],
        owner_module: "com.test.draft".to_string(),
    }
}

#[test]
fn preview_ir_carries_structured_toolpaths_and_custom_roles() {
    let doc = PreviewIrDoc::from_layers_with_custom_roles(&layers(), &[role()]);

    assert_eq!(doc.preview_ir_version, "1.0.0");
    assert_eq!(doc.custom_roles, vec![role()]);
    assert_eq!(doc.layers.len(), 2);
    let first = &doc.layers[0];
    assert_eq!(first.layer_index, 4);
    assert_eq!(first.z_mm, 0.2);
    assert_eq!(first.height_mm, 0.2);
    let chunk = &first.toolpaths[0];
    assert_eq!(chunk.role, "draft_wall");
    assert_eq!(chunk.tool_index, 2);
    assert_eq!(chunk.coordinates, vec![1.0, 2.0, 0.2, 3.0, 4.0, 0.2]);
    assert_eq!(chunk.widths_mm, vec![0.4, 0.6]);
    assert_eq!(chunk.speed_factor, 1.25);
    assert!((doc.layers[1].height_mm - 0.15).abs() < 1e-6);
    assert_eq!(doc.layers[1].toolpaths[0].role, "outer_wall");
}

#[test]
fn preview_ir_serializes_unified_overlay_geometry_and_roundtrips() {
    let mut doc = PreviewIrDoc::from_layers(&layers());
    let mut overlay = PreviewOverlay {
        name: "visual-debug".to_string(),
        rgb: [10, 20, 30],
        owner_module: "com.test.debug".to_string(),
        ..Default::default()
    };
    overlay.polygons.push(PreviewPolygon {
        coordinates: vec![0.0, 0.0, 0.2, 1.0, 0.0, 0.2, 0.0, 1.0, 0.2],
        holes: vec![vec![0.1, 0.1, 0.2, 0.2, 0.1, 0.2, 0.1, 0.2, 0.2]],
    });
    overlay.polylines.push(PreviewPolyline {
        coordinates: vec![0.0, 0.0, 0.2, 1.0, 1.0, 0.2],
        width_mm: 0.25,
    });
    overlay.markers.push(PreviewMarker {
        position: [1.0, 2.0, 0.2],
        kind: "seam".to_string(),
        label: Some("start".to_string()),
    });
    overlay.volumes.push(PreviewVolume {
        min: [0.0, 0.0, 0.0],
        max: [1.0, 1.0, 1.0],
        label: Some("support".to_string()),
    });
    doc.overlays.push(overlay);

    let json = serde_json::to_value(&doc).expect("Preview IR serializes");
    assert_eq!(json["preview_ir_version"], PREVIEW_IR_VERSION);
    assert_eq!(json["overlays"][0]["name"], "visual-debug");
    assert_eq!(
        json["overlays"][0]["polygons"][0]["holes"]
            .as_array()
            .map(Vec::len),
        Some(1)
    );
    assert_eq!(json["overlays"][0]["polylines"][0]["width_mm"], 0.25);
    assert_eq!(json["overlays"][0]["markers"][0]["kind"], "seam");
    assert_eq!(json["overlays"][0]["volumes"][0]["max"][2], 1.0);

    let decoded: PreviewIrDoc = serde_json::from_value(json).expect("Preview IR deserializes");
    assert_eq!(decoded, doc);
}

#[test]
fn rpc_defaults_to_neutral_and_versioned_preview_ir() {
    let request: SliceRequest = serde_json::from_str("{}").expect("empty request defaults");
    assert_eq!(request.compat_profile, CompatProfile::Neutral);
    assert_eq!(
        SliceRequest::default().compat_profile,
        CompatProfile::Neutral
    );

    let response = SliceResponse::default();
    assert_eq!(response.preview_ir.preview_ir_version, "1.0.0");
    assert!(response.preview_ir.layers.is_empty());
    assert!(response.preview_ir.overlays.is_empty());
}
