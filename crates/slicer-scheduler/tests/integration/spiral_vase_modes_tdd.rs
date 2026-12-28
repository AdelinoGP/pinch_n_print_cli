#![allow(missing_docs)]

//! AC-2: canonical `Print::validate` spiral-vase preconditions (copy count,
//! multi-material/incompatible regions) plus the relative-E guard.

use std::collections::{BTreeSet, HashMap};

use slicer_ir::sequential_print::PrintSequence;
use slicer_ir::{
    ConfigDelta, ConfigValue, FacetPaintData, ModifierKind, ModifierVolume, ObjectMesh, PaintLayer,
    PaintSemantic, PaintValue,
};
use slicer_scheduler::spiral_mode::{
    object_region_materials, validate_spiral_mode, validate_spiral_mode_for_objects,
    SpiralModeValidationError,
};

fn object_with_paint(id: &str, tool: u32) -> ObjectMesh {
    ObjectMesh {
        id: id.to_owned(),
        paint_data: Some(FacetPaintData {
            layers: vec![PaintLayer {
                semantic: PaintSemantic::Material,
                facet_values: vec![Some(PaintValue::ToolIndex(tool))],
                strokes: Vec::new(),
            }],
        }),
        ..Default::default()
    }
}

fn object_with_modifier_extruder(id: &str, tool: i64) -> ObjectMesh {
    ObjectMesh {
        id: id.to_owned(),
        modifier_volumes: vec![ModifierVolume::new(
            "mod".to_owned(),
            Default::default(),
            ConfigDelta {
                fields: HashMap::from([("extruder".to_owned(), ConfigValue::Int(tool))]),
            },
            0,
            ModifierKind::ParameterModifier,
        )],
        ..Default::default()
    }
}

/// AC-2(a): with `spiral_mode = true`, more than one object copy with
/// `print_sequence = "by layer"` fails naming `spiral_mode`; `"by object"`
/// passes; spiral off accepts by-layer copies.
#[test]
fn spiral_vase_modes_copy_count_requires_by_object() {
    let objects = vec![
        ObjectMesh {
            id: "copy-a".to_owned(),
            ..Default::default()
        },
        ObjectMesh {
            id: "copy-b".to_owned(),
            ..Default::default()
        },
    ];

    let error = validate_spiral_mode_for_objects(true, true, PrintSequence::ByLayer, &objects)
        .expect_err("multiple copies in spiral mode must require by-object print sequence");
    assert!(
        matches!(
            error,
            SpiralModeValidationError::MultipleCopiesRequireByObject {
                total_copies_count: 2
            }
        ),
        "expected copy-count validation failure, got {error:?}"
    );
    assert!(
        error.to_string().contains("spiral_mode"),
        "validation error must name spiral_mode: {error}"
    );

    validate_spiral_mode_for_objects(true, true, PrintSequence::ByObject, &objects)
        .expect("by-object print sequence permits multiple spiral copies");
    validate_spiral_mode_for_objects(false, true, PrintSequence::ByLayer, &objects)
        .expect("spiral_mode=false must not apply the copy-count restriction");
}

/// AC-2(b): an object whose regions reference multiple materials fails with a
/// fatal error naming `spiral_mode`; a single-material object passes.
#[test]
fn spiral_vase_modes_rejects_incompatible_multi_material_regions() {
    let multi_paint = vec![object_with_paint("painted", 1)];
    assert_eq!(
        object_region_materials(&multi_paint[0]),
        BTreeSet::from([0, 1]),
        "painted tool 1 plus the default object tool 0 are two materials"
    );
    let error = validate_spiral_mode_for_objects(true, true, PrintSequence::ByLayer, &multi_paint)
        .expect_err("multi-material painted object must be rejected in spiral mode");
    assert!(
        matches!(
            error,
            SpiralModeValidationError::IncompatibleMultiMaterialRegions {
                object_index: 0,
                ..
            }
        ),
        "expected multi-material region validation failure, got {error:?}"
    );
    assert!(
        error.to_string().contains("spiral_mode"),
        "validation error must name spiral_mode: {error}"
    );

    let multi_modifier = vec![object_with_modifier_extruder("modified", 1)];
    let error =
        validate_spiral_mode_for_objects(true, true, PrintSequence::ByLayer, &multi_modifier)
            .expect_err("modifier with extruder=1 differs from object extruder 0");
    assert!(matches!(
        error,
        SpiralModeValidationError::IncompatibleMultiMaterialRegions { .. }
    ));

    // Negative control: single material (only tool 0 painted, or object
    // extruder=1 with no other region) is accepted.
    let single = vec![object_with_paint("single", 0)];
    validate_spiral_mode_for_objects(true, true, PrintSequence::ByLayer, &single)
        .expect("single-material object must be accepted");
    let only_tool_one = ObjectMesh {
        config: slicer_ir::ObjectConfig {
            data: HashMap::from([("extruder".to_owned(), ConfigValue::Int(1))]),
        },
        ..Default::default()
    };
    assert_eq!(object_region_materials(&only_tool_one), BTreeSet::from([1]));
    validate_spiral_mode_for_objects(true, true, PrintSequence::ByLayer, &[only_tool_one])
        .expect("a single non-default material is compatible");
}

/// Recorded divergence guard: absolute E (`use_relative_e_distances = false`)
/// is rejected before SpiralVase transition ramps run.
#[test]
fn spiral_vase_modes_rejects_absolute_extrusion() {
    let object_materials = [BTreeSet::from([0])];
    let error = validate_spiral_mode(true, false, PrintSequence::ByLayer, 1, &object_materials)
        .expect_err("absolute extrusion must be rejected in spiral mode");
    assert_eq!(
        error,
        SpiralModeValidationError::AbsoluteExtrusionUnsupported
    );
    let message = error.to_string();
    assert!(
        message.contains("spiral_mode") && message.contains("use_relative_e_distances"),
        "absolute-E rejection must name both keys: {message}"
    );
    validate_spiral_mode(true, true, PrintSequence::ByLayer, 1, &object_materials)
        .expect("relative extrusion passes");
    validate_spiral_mode(false, false, PrintSequence::ByLayer, 1, &object_materials)
        .expect("spiral off ignores the extrusion-distance mode");
}
