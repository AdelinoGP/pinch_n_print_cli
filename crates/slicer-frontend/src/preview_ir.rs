//! Versioned, frontend-neutral Preview/Overlay IR (`preview-ir` `1.0.0`).
//!
//! Layer 1 G-code remains the interchange format for existing slicer viewers.
//! This document is Layer 2: structured geometry for web and native frontends
//! that must not scrape G-code text to reconstruct toolpaths or overlays.

use serde::{Deserialize, Serialize};
use slicer_gcode::roles::{custom_roles_for_layers, CustomRoleDefinition};
use slicer_ir::{ExtrusionRole, LayerCollectionIR};

/// Current Preview IR contract version.
pub const PREVIEW_IR_VERSION: &str = "1.0.0";

/// Root of the versioned Preview/Overlay IR document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreviewIrDoc {
    /// Contract version; currently exactly `1.0.0`.
    pub preview_ir_version: String,
    /// Custom-role display and ownership definitions.
    #[serde(default)]
    pub custom_roles: Vec<CustomRoleDefinition>,
    /// Structured per-layer toolpath buffers in millimetres.
    #[serde(default)]
    pub layers: Vec<PreviewLayer>,
    /// Named module-contributed 3D overlay buckets.
    #[serde(default)]
    pub overlays: Vec<PreviewOverlay>,
}

impl Default for PreviewIrDoc {
    fn default() -> Self {
        Self {
            preview_ir_version: PREVIEW_IR_VERSION.to_string(),
            custom_roles: Vec::new(),
            layers: Vec::new(),
            overlays: Vec::new(),
        }
    }
}

impl PreviewIrDoc {
    /// Build Preview IR from finalized structured layers.
    #[must_use]
    pub fn from_layers(layers: &[LayerCollectionIR]) -> Self {
        Self::from_layers_with_custom_roles(layers, &[])
    }

    /// Build Preview IR with explicit custom-role metadata taking precedence
    /// over deterministic fallback definitions.
    #[must_use]
    pub fn from_layers_with_custom_roles(
        layers: &[LayerCollectionIR],
        custom_roles: &[CustomRoleDefinition],
    ) -> Self {
        let mut previous_z: Option<f32> = None;
        let preview_layers = layers
            .iter()
            .map(|layer| {
                let height_mm = previous_z.map_or(layer.z, |previous| layer.z - previous);
                previous_z = Some(layer.z);
                PreviewLayer {
                    layer_index: layer.global_layer_index,
                    z_mm: layer.z,
                    height_mm,
                    toolpaths: layer
                        .ordered_entities
                        .iter()
                        .map(|entity| {
                            let path = &entity.path;
                            let mut coordinates = Vec::with_capacity(path.points.len() * 3);
                            let mut widths_mm = Vec::with_capacity(path.points.len());
                            for point in &path.points {
                                coordinates.extend_from_slice(&[point.x, point.y, point.z]);
                                widths_mm.push(point.width);
                            }
                            PreviewToolpathChunk {
                                role: preview_role_id(&path.role),
                                tool_index: entity.tool_index,
                                coordinates,
                                widths_mm,
                                speed_factor: path.speed_factor,
                            }
                        })
                        .collect(),
                }
            })
            .collect();
        Self {
            custom_roles: custom_roles_for_layers(layers, custom_roles),
            layers: preview_layers,
            ..Self::default()
        }
    }
}

/// One layer's structured toolpath chunks.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewLayer {
    /// Global layer index from the finalized layer IR.
    pub layer_index: u32,
    /// Layer Z in millimetres.
    pub z_mm: f32,
    /// Distance from the preceding layer Z in millimetres.
    pub height_mm: f32,
    /// Toolpath chunks in emission order.
    #[serde(default)]
    pub toolpaths: Vec<PreviewToolpathChunk>,
}

/// One renderable polyline and its per-vertex extrusion metadata.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewToolpathChunk {
    /// Canonical role ID, or the exact ID of a custom role.
    pub role: String,
    /// Resolved zero-based tool/extruder index.
    pub tool_index: u32,
    /// Flat `[x0, y0, z0, x1, y1, z1, ...]` coordinates in millimetres.
    pub coordinates: Vec<f32>,
    /// One extrusion width in millimetres per coordinate triple.
    pub widths_mm: Vec<f32>,
    /// Authored speed multiplier for this path.
    pub speed_factor: f32,
}

/// A named 3D overlay bucket contributed by a module or host diagnostic.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewOverlay {
    /// Stable overlay bucket name, such as `support-preview` or `visual-debug`.
    pub name: String,
    /// Default overlay color.
    pub rgb: [u8; 3],
    /// Module that contributed this overlay.
    pub owner_module: String,
    /// Filled polygon geometry.
    #[serde(default)]
    pub polygons: Vec<PreviewPolygon>,
    /// Open or closed polyline geometry.
    #[serde(default)]
    pub polylines: Vec<PreviewPolyline>,
    /// Point markers and diagnostic glyphs.
    #[serde(default)]
    pub markers: Vec<PreviewMarker>,
    /// Axis-aligned diagnostic/support volumes.
    #[serde(default)]
    pub volumes: Vec<PreviewVolume>,
}

/// A filled polygon with optional flat-coordinate holes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewPolygon {
    /// Flat `[x0, y0, z0, ...]` outer-ring coordinates in millimetres.
    pub coordinates: Vec<f32>,
    /// Flat-coordinate inner rings in millimetres.
    #[serde(default)]
    pub holes: Vec<Vec<f32>>,
}

/// A renderable overlay polyline.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewPolyline {
    /// Flat `[x0, y0, z0, ...]` coordinates in millimetres.
    pub coordinates: Vec<f32>,
    /// Stroke width in millimetres.
    pub width_mm: f32,
}

/// A point marker in an overlay bucket.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewMarker {
    /// Marker position in millimetres.
    pub position: [f32; 3],
    /// Frontend-neutral marker/glyph kind.
    pub kind: String,
    /// Optional display label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// An axis-aligned overlay volume in millimetres.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct PreviewVolume {
    /// Minimum corner in millimetres.
    pub min: [f32; 3],
    /// Maximum corner in millimetres.
    pub max: [f32; 3],
    /// Optional display label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Return the stable wire ID for an extrusion role.
#[must_use]
pub fn preview_role_id(role: &ExtrusionRole) -> String {
    match role {
        ExtrusionRole::OuterWall => "outer_wall",
        ExtrusionRole::InnerWall => "inner_wall",
        ExtrusionRole::ThinWall => "thin_wall",
        ExtrusionRole::OverhangPerimeter => "overhang_perimeter",
        ExtrusionRole::TopSolidInfill => "top_solid_infill",
        ExtrusionRole::BottomSolidInfill => "bottom_solid_infill",
        ExtrusionRole::InternalSolidInfill => "internal_solid_infill",
        ExtrusionRole::SparseInfill => "sparse_infill",
        ExtrusionRole::BridgeInfill => "bridge_infill",
        ExtrusionRole::InternalBridgeInfill => "internal_bridge_infill",
        ExtrusionRole::SupportMaterial => "support_material",
        ExtrusionRole::SupportInterface => "support_interface",
        ExtrusionRole::SupportBaseInterface => "support_base_interface",
        ExtrusionRole::Skirt => "skirt",
        ExtrusionRole::Brim => "brim",
        ExtrusionRole::WipeTower => "wipe_tower",
        ExtrusionRole::PrimeTower => "prime_tower",
        ExtrusionRole::Ironing => "ironing",
        ExtrusionRole::Custom(id) => return id.clone(),
        ExtrusionRole::GapFill => "gap_fill",
        ExtrusionRole::RaftInfill => "raft_infill",
    }
    .to_string()
}
