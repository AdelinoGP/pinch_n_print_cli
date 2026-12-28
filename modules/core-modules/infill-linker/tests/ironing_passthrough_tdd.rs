#![allow(missing_docs)]

use infill_linker::InfillLinker;
use slicer_ir::{ExtrusionPath3D, ExtrusionRole, InfillRegion, Point3WithWidth};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::traits::LayerModule;

fn path(role: ExtrusionRole, speed_factor: f32, x_offset: f32) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: x_offset,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_offset + 2.0,
                y: 1.0,
                z: 0.2,
                width: 0.35,
                flow_factor: 0.8,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_offset + 4.0,
                y: 0.5,
                z: 0.2,
                width: 0.45,
                flow_factor: 1.2,
                ..Default::default()
            },
        ],
        speed_factor,
        ..extrusion_path3d_base(role)
    }
}

fn prior_infill() -> Vec<InfillRegion> {
    vec![
        // exhaustive: this carrier fixture explicitly sets every InfillRegion field used by the roundtrip assertion.
        InfillRegion {
            object_id: "object-a".to_string(),
            region_id: 7,
            variant_chain: Vec::new(),
            sparse_infill: vec![path(ExtrusionRole::SparseInfill, 0.91, 0.0)],
            solid_infill: vec![path(ExtrusionRole::TopSolidInfill, 1.13, 1.0)],
            ironing: vec![
                path(ExtrusionRole::Ironing, 0.73, 2.0),
                path(ExtrusionRole::Ironing, 1.25, 3.0),
            ],
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: Vec::new(),
        },
        // exhaustive: this carrier fixture explicitly sets every InfillRegion field used by the roundtrip assertion.
        InfillRegion {
            object_id: "object-b".to_string(),
            region_id: 11,
            variant_chain: Vec::new(),
            sparse_infill: vec![],
            solid_infill: vec![],
            ironing: vec![path(ExtrusionRole::Ironing, 0.66, -2.0)],
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: Vec::new(),
        },
    ]
}

#[test]
fn ironing_passthrough_identical() {
    // Packet 06 (5c-prime item 11): the module config holds every key this
    // pass-through path reads — `infill_overlap` and `line_width` on the
    // module-config path, plus the registry-required region keys
    // (`infill_density`, `layer_height`, `infill_anchor_max`) — at
    // manifest-default values (infill-linker.toml [config.schema]).
    let config = ConfigViewBuilder::new()
        .float("infill_overlap", 0.45)
        .float("line_width", 0.4)
        .float("sparse_infill_density", 0.2)
        .float("layer_height", 0.2)
        .float_or_percent("infill_anchor_max", 20.0, false)
        .build();
    let module = InfillLinker::from_config(&config).unwrap();
    let prior = prior_infill();
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill_postprocess(0, &[], &prior, &mut output, &config)
        .unwrap();

    let expected_sparse: Vec<_> = prior
        .iter()
        .flat_map(|region| region.sparse_infill.iter().cloned())
        .collect();
    let expected_solid: Vec<_> = prior
        .iter()
        .flat_map(|region| region.solid_infill.iter().cloned())
        .collect();
    let expected_ironing: Vec<_> = prior
        .iter()
        .flat_map(|region| region.ironing.iter().cloned())
        .collect();

    assert_eq!(output.sparse_paths(), expected_sparse.as_slice());
    assert_eq!(output.solid_paths(), expected_solid.as_slice());
    assert_eq!(output.ironing_paths(), expected_ironing.as_slice());
    assert_eq!(
        output.sparse_path_origins(),
        &[Some(slicer_sdk::builders::RegionOrigin {
            object_id: "object-a".to_string(),
            region_id: 7,
            variant_chain: Vec::new(),
        })]
    );
    assert_eq!(
        output.solid_path_origins(),
        &[Some(slicer_sdk::builders::RegionOrigin {
            object_id: "object-a".to_string(),
            region_id: 7,
            variant_chain: Vec::new(),
        })]
    );
    assert_eq!(
        output.ironing_path_origins(),
        &[
            Some(slicer_sdk::builders::RegionOrigin {
                object_id: "object-a".to_string(),
                region_id: 7,
                variant_chain: Vec::new(),
            }),
            Some(slicer_sdk::builders::RegionOrigin {
                object_id: "object-a".to_string(),
                region_id: 7,
                variant_chain: Vec::new(),
            }),
            Some(slicer_sdk::builders::RegionOrigin {
                object_id: "object-b".to_string(),
                region_id: 11,
                variant_chain: Vec::new(),
            }),
        ]
    );
}
