//! Spiral vase mode pre-slice validation (`Print::validate`, `Print.cpp`).
//!
//! Canonical `Print::validate` rejects spiral-vase prints when:
//! 1. more than one object copy is printed with a non-`ByObject` print
//!    sequence (`total_copies_count > 1 && print_sequence != ByObject`);
//! 2. an object contains regions with incompatible materials/perimeters;
//! 3. (recorded port divergence) extruder distances are absolute, because the
//!    SpiralVase transition flow ramps only apply reliably with relative E.

use std::collections::BTreeSet;
use std::fmt;

use slicer_ir::sequential_print::PrintSequence;
use slicer_ir::{ConfigValue, ObjectMesh, PaintValue};

/// One spiral-vase validation failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpiralModeValidationError {
    /// Several copies were requested while `print_sequence` is not
    /// `"by object"` (canonical `Print::validate` copy-count check).
    MultipleCopiesRequireByObject {
        /// Number of object copies/instances on the plate.
        total_copies_count: usize,
    },
    /// An object's regions reference more than one material/tool, which
    /// canonical `Print::validate` rejects for spiral vase mode.
    IncompatibleMultiMaterialRegions {
        /// Zero-based object index in the mesh.
        object_index: usize,
        /// Distinct material/tool indices found across the object's regions.
        materials: Vec<u32>,
    },
    /// Absolute extrusion distances were requested; the SpiralVase transition
    /// flow ramp requires relative E (`use_relative_e_distances = true`).
    AbsoluteExtrusionUnsupported,
}

impl fmt::Display for SpiralModeValidationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MultipleCopiesRequireByObject { total_copies_count } => write!(
                formatter,
                "spiral_mode: please select \"By object\" print sequence to print multiple objects in spiral vase mode (found {total_copies_count} copies)"
            ),
            Self::IncompatibleMultiMaterialRegions {
                object_index,
                materials,
            } => write!(
                formatter,
                "spiral_mode: spiral (vase) mode does not work when an object contains more than one material (object index {object_index}, materials {materials:?})"
            ),
            Self::AbsoluteExtrusionUnsupported => write!(
                formatter,
                "spiral_mode: absolute extruder distances are not supported; set use_relative_e_distances = true"
            ),
        }
    }
}

impl std::error::Error for SpiralModeValidationError {}

/// Distinct material/tool indices referenced by an object's regions.
///
/// Reads the object-level `extruder`, every parameter modifier's `extruder`,
/// and both paint channels (`facet_values` and `strokes`). Unpainted/unassigned
/// regions default to tool 0, matching `model_tool_reference`.
#[must_use]
pub fn object_region_materials(object: &ObjectMesh) -> BTreeSet<u32> {
    fn extruder_of(values: &std::collections::HashMap<String, ConfigValue>) -> Option<u32> {
        match values.get("extruder") {
            Some(ConfigValue::Int(tool)) if *tool >= 0 => u32::try_from(*tool).ok(),
            _ => None,
        }
    }

    let mut materials = BTreeSet::new();
    materials.insert(extruder_of(&object.config.data).unwrap_or(0));
    for modifier in &object.modifier_volumes {
        if let Some(tool) = extruder_of(&modifier.config_delta.fields) {
            materials.insert(tool);
        }
    }
    if let Some(paint_data) = &object.paint_data {
        for layer in &paint_data.layers {
            for value in layer.facet_values.iter().flatten() {
                if let PaintValue::ToolIndex(tool) = value {
                    materials.insert(*tool);
                }
            }
            for stroke in &layer.strokes {
                if let PaintValue::ToolIndex(tool) = &stroke.value {
                    materials.insert(*tool);
                }
            }
        }
    }
    materials
}

/// Validate spiral-vase preconditions against per-object material sets.
///
/// Checks run in canonical order: copy count, per-object material
/// compatibility, then the port's absolute-extrusion guard.
pub fn validate_spiral_mode(
    spiral_mode: bool,
    use_relative_e_distances: bool,
    print_sequence: PrintSequence,
    total_copies_count: usize,
    object_materials: &[BTreeSet<u32>],
) -> Result<(), SpiralModeValidationError> {
    if !spiral_mode {
        return Ok(());
    }
    if total_copies_count > 1 && print_sequence != PrintSequence::ByObject {
        return Err(SpiralModeValidationError::MultipleCopiesRequireByObject {
            total_copies_count,
        });
    }
    for (object_index, materials) in object_materials.iter().enumerate() {
        if materials.len() > 1 {
            return Err(
                SpiralModeValidationError::IncompatibleMultiMaterialRegions {
                    object_index,
                    materials: materials.iter().copied().collect(),
                },
            );
        }
    }
    if !use_relative_e_distances {
        return Err(SpiralModeValidationError::AbsoluteExtrusionUnsupported);
    }
    Ok(())
}

/// Validate spiral-vase preconditions directly over a mesh's objects.
///
/// `total_copies_count` is the number of `MeshIR::objects` instances (each
/// 3MF build item is one printed copy in this port).
pub fn validate_spiral_mode_for_objects(
    spiral_mode: bool,
    use_relative_e_distances: bool,
    print_sequence: PrintSequence,
    objects: &[ObjectMesh],
) -> Result<(), SpiralModeValidationError> {
    let materials: Vec<BTreeSet<u32>> = objects.iter().map(object_region_materials).collect();
    validate_spiral_mode(
        spiral_mode,
        use_relative_e_distances,
        print_sequence,
        objects.len(),
        &materials,
    )
}
