//! The one guest-to-host rule for [`PaintValue`].
//!
//! The WIT `paint-value` variant carries `flag`, `scalar` and `tool-index`
//! only. A module output holding [`PaintValue::Custom`] therefore cannot cross
//! the boundary, and every guest-to-host conversion of one is a fatal
//! [`ModuleError`] with code [`UNREPRESENTABLE_PAINT_VALUE_CODE`].
//!
//! Both transports use this module. The `#[slicer_module]` WASM glue converts
//! each value through [`wire_variant_chain`] or
//! [`wire_wall_feature_flags_custom`]; the native adapters call the `check_*`
//! function for their output, which applies the same two functions to the same
//! items, in the order the WASM glue drains them.
//!
//! Host-to-guest views are not covered by this rule. The preparation capability
//! transport (`preparation-paint-value`) has its own `custom` case and is
//! lossless.

use std::collections::HashMap;

use slicer_ir::{PaintSemantic, PaintValue, WallLoop};

use crate::builders::{
    InfillOutputBuilder, PerimeterOutputBuilder, RegionOrigin, SupportOutputBuilder,
};
use crate::error::ModuleError;
use crate::prepass_builders::{SeamPlanningOutput, SlicePostProcessOutput, SupportGeometryOutput};

/// `module-error` code for a paint value that cannot cross the WIT boundary.
pub const UNREPRESENTABLE_PAINT_VALUE_CODE: u32 = 12;

/// Message for a `Custom` value inside a variant chain (region identity).
pub const CUSTOM_VARIANT_CHAIN_MESSAGE: &str =
    "custom paint values cannot cross the WIT boundary as variant-chain identity";

/// Message for a `Custom` value inside `WallFeatureFlags::custom`.
pub const CUSTOM_WALL_FEATURE_FLAG_MESSAGE: &str =
    "custom paint values cannot cross the WIT boundary as wall feature flags";

/// Message for a `Custom` value inside a segment-annotation update.
pub const CUSTOM_SEGMENT_ANNOTATION_MESSAGE: &str =
    "custom paint values cannot cross the WIT boundary as segment annotations";

/// A paint value the WIT `paint-value` variant can carry. Each world's glue
/// maps it onto its own generated enum.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WirePaintValue {
    /// WIT `flag`.
    Flag(bool),
    /// WIT `scalar`.
    Scalar(f32),
    /// WIT `tool-index`.
    ToolIndex(u32),
}

fn wire_paint_value(value: &PaintValue, message: &str) -> Result<WirePaintValue, ModuleError> {
    match value {
        PaintValue::Flag(v) => Ok(WirePaintValue::Flag(*v)),
        PaintValue::Scalar(v) => Ok(WirePaintValue::Scalar(*v)),
        PaintValue::ToolIndex(v) => Ok(WirePaintValue::ToolIndex(*v)),
        PaintValue::Custom(_) => Err(ModuleError::fatal(
            UNREPRESENTABLE_PAINT_VALUE_CODE,
            message,
        )),
    }
}

/// Convert an ordered variant chain to its wire form, preserving order.
pub fn wire_variant_chain(
    chain: &[(String, PaintValue)],
) -> Result<Vec<(String, WirePaintValue)>, ModuleError> {
    chain
        .iter()
        .map(|(semantic, value)| {
            let value = wire_paint_value(value, CUSTOM_VARIANT_CHAIN_MESSAGE)?;
            Ok((semantic.clone(), value))
        })
        .collect()
}

/// Convert `WallFeatureFlags::custom` to its wire form, sorted by key.
pub fn wire_wall_feature_flags_custom(
    custom: &HashMap<String, PaintValue>,
) -> Result<Vec<(String, WirePaintValue)>, ModuleError> {
    let mut entries = custom
        .iter()
        .map(|(key, value)| {
            let value = wire_paint_value(value, CUSTOM_WALL_FEATURE_FLAG_MESSAGE)?;
            Ok((key.clone(), value))
        })
        .collect::<Result<Vec<_>, ModuleError>>()?;
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(entries)
}

/// One semantic's per-polygon, per-vertex values in wire form.
pub type WireSegmentAnnotation = (PaintSemantic, Vec<Vec<Option<WirePaintValue>>>);

/// Convert a segment-annotation map to its wire form. `PaintSemantic::Custom`
/// tags cross (the WIT semantic has a `custom` case); `PaintValue::Custom`
/// values do not.
pub fn wire_segment_annotations(
    annotations: &HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>,
) -> Result<Vec<WireSegmentAnnotation>, ModuleError> {
    annotations
        .iter()
        .map(|(semantic, polygons)| {
            let semantic = match semantic {
                // A custom tag colliding with a built-in registry key is
                // rejected exactly like the WASM leg's `convert_paint_semantic`.
                PaintSemantic::Custom(name) => {
                    PaintSemantic::custom(name.clone()).map_err(custom_semantic_error)?
                }
                builtin => builtin.clone(),
            };
            let polygons = polygons
                .iter()
                .map(|values| {
                    values
                        .iter()
                        .map(|value| {
                            value
                                .as_ref()
                                .map(|v| wire_paint_value(v, CUSTOM_SEGMENT_ANNOTATION_MESSAGE))
                                .transpose()
                        })
                        .collect::<Result<Vec<_>, ModuleError>>()
                })
                .collect::<Result<Vec<_>, ModuleError>>()?;
            Ok((semantic, polygons))
        })
        .collect()
}

/// Check every region-key chain a finalization output sends to the host, in
/// the WASM drain's order: entity pushes, then `InsertEntityAt` merge ops.
pub fn check_finalization_output(
    output: &crate::traits::FinalizationOutputBuilder,
) -> Result<(), ModuleError> {
    for (_, _, _, key, _) in output.priority_pushes() {
        check_chain(&key.variant_chain)?;
    }
    for op in output.merge_ops() {
        if let crate::traits::MergeOp::InsertEntityAt { region_key, .. } = op {
            check_chain(&region_key.variant_chain)?;
        }
    }
    Ok(())
}

/// Check every variant chain a seam-planning output sends to the host.
pub fn check_seam_planning_output(output: &SeamPlanningOutput) -> Result<(), ModuleError> {
    output
        .entries()
        .iter()
        .try_for_each(|entry| check_chain(&entry.variant_chain))
}

/// `module-error` code the WASM glue reports when a host output-builder
/// call returns `Err` (the prepass `push-*` / `set-*` contract).
pub const OUTPUT_BUILDER_REJECTED_CODE: u32 = 11;

/// `module-error` code for a guest→host `PaintSemantic::Custom` whose name
/// collides with a built-in registry key (packet 14, paint-semantic-ssot).
pub const COLLIDING_CUSTOM_SEMANTIC_CODE: u32 = 14;

/// Project a `slicer_ir::CustomSemanticError` into the SDK `ModuleError` the
/// generated WIT→IR converters propagate. The return type is spelled fully
/// qualified on purpose: the generated glue in `slicer-macros` names the WIT
/// `slicer::common::module_errors::ModuleError`, and a bare `ModuleError`
/// here would read as if the two were the same type. The per-world
/// `__slicer_error_out` shim carries code 14 and this message across
/// verbatim, field-wise.
pub fn custom_semantic_error(
    error: slicer_ir::CustomSemanticError,
) -> ::slicer_sdk::error::ModuleError {
    ::slicer_sdk::error::ModuleError::fatal(COLLIDING_CUSTOM_SEMANTIC_CODE, error.to_string())
}

/// Host rejection for an empty `region-key.object-id` on
/// `slice-postprocess-output`.
pub const SLICE_POSTPROCESS_EMPTY_OBJECT_ID_MESSAGE: &str =
    "slice-postprocess-output: object-id must be non-empty";

/// Host rejection for a non-finite `path-z-update.z` on
/// `slice-postprocess-output`.
pub const SLICE_POSTPROCESS_NON_FINITE_Z_MESSAGE: &str =
    "slice-postprocess-output: path-z must be finite";

/// Check a prepass slice-postprocess output (`PrePass::SliceTransform` /
/// `PrePass::SlicePostProcess`) the way the WASM leg would: in drain order
/// (polygons, uncompensated polygons, path-Z), each call's variant chain
/// (code 12), then the host builder's own cheap rejections (empty
/// object-id, non-finite Z; code 11). Region/path/vertex existence is
/// checked by the host commit, which holds the `SliceIR`.
pub fn check_prepass_slice_postprocess_output(
    output: &SlicePostProcessOutput,
) -> Result<(), ModuleError> {
    let rejected = |message: &str| ModuleError::fatal(OUTPUT_BUILDER_REJECTED_CODE, message);
    let check_key = |key: &slicer_ir::RegionKey| -> Result<(), ModuleError> {
        check_chain(&key.variant_chain)?;
        if key.object_id.is_empty() {
            return Err(rejected(SLICE_POSTPROCESS_EMPTY_OBJECT_ID_MESSAGE));
        }
        Ok(())
    };
    for (key, _) in output.polygon_updates() {
        check_key(key)?;
    }
    for (key, _) in output.uncompensated_updates() {
        check_key(key)?;
    }
    for update in output.path_z_updates() {
        check_key(&update.key)?;
        if !update.z.is_finite() {
            return Err(rejected(SLICE_POSTPROCESS_NON_FINITE_Z_MESSAGE));
        }
    }
    Ok(())
}

/// Check every variant chain a support-geometry output sends to the host.
pub fn check_support_geometry_output(output: &SupportGeometryOutput) -> Result<(), ModuleError> {
    output
        .entries()
        .iter()
        .try_for_each(|entry| check_chain(&entry.variant_chain))
}

/// Check every origin and wall feature flag a perimeter output sends to the
/// host.
///
/// The resolved-seam origin is included: both legs send the resolved seam
/// under that origin.
pub fn check_perimeter_output(output: &PerimeterOutputBuilder) -> Result<(), ModuleError> {
    for (wall, origin) in output.wall_loops().iter().zip(output.wall_loop_origins()) {
        check_origin(origin)?;
        check_wall(wall)?;
    }
    for (areas, origin) in output
        .infill_areas()
        .iter()
        .zip(output.infill_areas_origins())
    {
        // The drain skips an empty call before it sends the call's origin.
        if !areas.is_empty() {
            check_origin(origin)?;
        }
    }
    output
        .seam_candidate_origins()
        .iter()
        .try_for_each(check_origin)?;
    for ((_, _, wall), origin) in output
        .rotated_wall_loops()
        .iter()
        .zip(output.rotated_wall_loop_origins())
    {
        check_origin(origin)?;
        check_wall(wall)?;
    }
    match output.resolved_seam_origin() {
        Some(origin) => check_chain(&origin.variant_chain),
        None => Ok(()),
    }
}

/// Check every origin an infill output sends to the host.
pub fn check_infill_output(output: &InfillOutputBuilder) -> Result<(), ModuleError> {
    output
        .sparse_path_origins()
        .iter()
        .chain(output.solid_path_origins())
        .chain(output.ironing_path_origins())
        .chain(output.raft_fill_origins())
        .try_for_each(check_origin)
}

/// Check every origin a support output sends to the host.
pub fn check_support_output(output: &SupportOutputBuilder) -> Result<(), ModuleError> {
    output
        .support_path_origins()
        .iter()
        .chain(output.interface_path_origins())
        .chain(output.raft_path_origins())
        .try_for_each(check_origin)
}

fn check_chain(chain: &[(String, PaintValue)]) -> Result<(), ModuleError> {
    wire_variant_chain(chain).map(|_| ())
}

fn check_origin(origin: &Option<RegionOrigin>) -> Result<(), ModuleError> {
    match origin {
        Some(origin) => check_chain(&origin.variant_chain),
        None => Ok(()),
    }
}

fn check_wall(wall: &WallLoop) -> Result<(), ModuleError> {
    wall.feature_flags
        .iter()
        .try_for_each(|flags| wire_wall_feature_flags_custom(&flags.custom).map(|_| ()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prepass_types::{SeamPlanEntry, SupportPlanEntry};
    use slicer_ir::{
        ExPolygon, ExtrusionPath3D, ExtrusionRole, LoopType, Point3, Point3WithWidth, RegionKey,
        WallBoundaryType, WallFeatureFlags, WidthProfile,
    };

    fn custom_chain() -> Vec<(String, PaintValue)> {
        vec![
            ("fuzzy_skin".to_string(), PaintValue::Flag(true)),
            ("material".to_string(), PaintValue::Custom("x".to_string())),
        ]
    }

    fn representable_chain() -> Vec<(String, PaintValue)> {
        vec![
            ("material".to_string(), PaintValue::ToolIndex(2)),
            ("density".to_string(), PaintValue::Scalar(0.5)),
            ("fuzzy_skin".to_string(), PaintValue::Flag(true)),
        ]
    }

    #[track_caller]
    fn assert_fatal(result: Result<(), ModuleError>, message: &str, label: &str) {
        assert_eq!(
            result,
            Err(ModuleError {
                code: 12,
                message: message.to_string(),
                fatal: true,
            }),
            "{label}"
        );
    }

    const CHAIN: &str =
        "custom paint values cannot cross the WIT boundary as variant-chain identity";
    const FLAG: &str = "custom paint values cannot cross the WIT boundary as wall feature flags";

    fn path() -> ExtrusionPath3D {
        // exhaustive: ExtrusionPath3D has no Default
        ExtrusionPath3D {
            points: Vec::new(),
            role: ExtrusionRole::SparseInfill,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        }
    }

    fn wall(custom: HashMap<String, PaintValue>) -> WallLoop {
        // exhaustive: WallLoop has no Default
        WallLoop {
            perimeter_index: 0,
            loop_type: LoopType::Outer,
            path: path(),
            width_profile: WidthProfile { widths: Vec::new() },
            feature_flags: vec![WallFeatureFlags {
                custom,
                ..Default::default()
            }],
            boundary_type: WallBoundaryType::ExteriorSurface,
        }
    }

    fn custom_flags() -> HashMap<String, PaintValue> {
        HashMap::from([("k".to_string(), PaintValue::Custom("x".to_string()))])
    }

    #[test]
    fn variant_chain_keeps_order_and_representable_values() {
        assert_eq!(
            wire_variant_chain(&representable_chain()),
            Ok(vec![
                ("material".to_string(), WirePaintValue::ToolIndex(2)),
                ("density".to_string(), WirePaintValue::Scalar(0.5)),
                ("fuzzy_skin".to_string(), WirePaintValue::Flag(true)),
            ])
        );
    }

    #[test]
    fn variant_chain_with_custom_is_fatal_code_12() {
        assert_fatal(
            wire_variant_chain(&custom_chain()).map(|_| ()),
            CHAIN,
            "chain",
        );
    }

    #[test]
    fn wall_flags_are_sorted_by_key() {
        let custom = representable_chain().into_iter().collect();
        assert_eq!(
            wire_wall_feature_flags_custom(&custom),
            Ok(vec![
                ("density".to_string(), WirePaintValue::Scalar(0.5)),
                ("fuzzy_skin".to_string(), WirePaintValue::Flag(true)),
                ("material".to_string(), WirePaintValue::ToolIndex(2)),
            ])
        );
    }

    #[test]
    fn wall_flags_with_custom_are_fatal_code_12() {
        assert_fatal(
            wire_wall_feature_flags_custom(&custom_flags()).map(|_| ()),
            FLAG,
            "flags",
        );
    }

    #[test]
    fn seam_planning_output_is_checked() {
        for (chain, rejected) in [(representable_chain(), false), (custom_chain(), true)] {
            let mut output = SeamPlanningOutput::new();
            output
                .push_seam_plan(SeamPlanEntry {
                    variant_chain: chain,
                    ..Default::default()
                })
                .unwrap();
            let result = check_seam_planning_output(&output);
            if rejected {
                assert_fatal(result, CHAIN, "seam");
            } else {
                assert_eq!(result, Ok(()));
            }
        }
    }

    #[test]
    fn support_geometry_output_is_checked() {
        for (chain, rejected) in [(representable_chain(), false), (custom_chain(), true)] {
            let mut output = SupportGeometryOutput::new();
            output
                .push_support_plan_entry(SupportPlanEntry {
                    variant_chain: chain,
                    ..Default::default()
                })
                .unwrap();
            let result = check_support_geometry_output(&output);
            if rejected {
                assert_fatal(result, CHAIN, "support plan");
            } else {
                assert_eq!(result, Ok(()));
            }
        }
    }

    #[test]
    fn prepass_slice_postprocess_output_is_checked() {
        use crate::prepass_types::PathZUpdate;
        let key = |object_id: &str, variant_chain| RegionKey {
            global_layer_index: 0,
            object_id: object_id.to_string(),
            region_id: 0,
            variant_chain,
        };
        let mut clean = SlicePostProcessOutput::new();
        clean
            .set_polygons(key("obj", representable_chain()), Vec::new())
            .unwrap();
        clean
            .set_uncompensated_polygons(key("obj", representable_chain()), Vec::new())
            .unwrap();
        clean
            .set_path_z(PathZUpdate {
                key: key("obj", representable_chain()),
                z: 0.2,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(check_prepass_slice_postprocess_output(&clean), Ok(()));

        let mut chain = SlicePostProcessOutput::new();
        chain
            .set_uncompensated_polygons(key("obj", custom_chain()), Vec::new())
            .unwrap();
        assert_fatal(
            check_prepass_slice_postprocess_output(&chain),
            CHAIN,
            "uncompensated",
        );

        let mut empty_id = SlicePostProcessOutput::new();
        empty_id
            .set_polygons(key("", representable_chain()), Vec::new())
            .unwrap();
        assert_eq!(
            check_prepass_slice_postprocess_output(&empty_id),
            Err(ModuleError::fatal(
                OUTPUT_BUILDER_REJECTED_CODE,
                SLICE_POSTPROCESS_EMPTY_OBJECT_ID_MESSAGE
            ))
        );

        let mut nan_z = SlicePostProcessOutput::new();
        nan_z
            .set_path_z(PathZUpdate {
                key: key("obj", representable_chain()),
                z: f32::NAN,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(
            check_prepass_slice_postprocess_output(&nan_z),
            Err(ModuleError::fatal(
                OUTPUT_BUILDER_REJECTED_CODE,
                SLICE_POSTPROCESS_NON_FINITE_Z_MESSAGE
            ))
        );
    }

    type PerimeterPush = fn(&mut PerimeterOutputBuilder, HashMap<String, PaintValue>);

    #[test]
    fn perimeter_origins_and_wall_flags_are_checked() {
        let pushes: [(&str, PerimeterPush, bool); 5] = [
            (
                "wall",
                |out, custom| out.push_wall_loop(wall(custom)).unwrap(),
                true,
            ),
            (
                "rotated",
                |out, custom| {
                    out.push_reordered_wall_loop(Point3WithWidth::default(), 0, wall(custom))
                        .unwrap()
                },
                true,
            ),
            (
                "infill areas",
                |out, _| out.set_infill_areas(vec![ExPolygon::default()]).unwrap(),
                false,
            ),
            (
                "seam candidate",
                |out, _| out.push_seam_candidate(Point3::default(), 1.0).unwrap(),
                false,
            ),
            (
                "resolved seam",
                |out, _| {
                    out.set_resolved_seam(Point3WithWidth::default(), 0)
                        .unwrap()
                },
                false,
            ),
        ];
        for (label, push, carries_flags) in pushes {
            let mut clean = PerimeterOutputBuilder::new();
            clean.begin_region("obj", 0, &representable_chain());
            push(&mut clean, HashMap::new());
            assert_eq!(check_perimeter_output(&clean), Ok(()), "{label}");

            let mut origin = PerimeterOutputBuilder::new();
            origin.begin_region("obj", 0, &custom_chain());
            push(&mut origin, HashMap::new());
            assert_fatal(check_perimeter_output(&origin), CHAIN, label);

            if carries_flags {
                let mut flags = PerimeterOutputBuilder::new();
                push(&mut flags, custom_flags());
                assert_fatal(check_perimeter_output(&flags), FLAG, label);
            }
        }
    }

    #[test]
    fn origins_that_are_never_drained_are_not_rejected() {
        // `begin_region` alone converts nothing, and the drain skips an empty
        // infill-areas call before it sends that call's origin.
        let mut output = PerimeterOutputBuilder::new();
        output.begin_region("obj", 0, &custom_chain());
        output.set_infill_areas(Vec::new()).unwrap();
        assert_eq!(check_perimeter_output(&output), Ok(()));
    }

    type InfillPush = fn(&mut InfillOutputBuilder);

    #[test]
    fn infill_origins_are_checked() {
        let pushes: [(&str, InfillPush); 4] = [
            ("sparse", |out| out.push_sparse_path(path()).unwrap()),
            ("solid", |out| out.push_solid_path(path()).unwrap()),
            ("ironing", |out| out.push_ironing_path(path()).unwrap()),
            ("raft fill", |out| out.push_raft_fill(Vec::new()).unwrap()),
        ];
        for (label, push) in pushes {
            let mut clean = InfillOutputBuilder::new();
            clean.begin_region("obj", 0, &representable_chain());
            push(&mut clean);
            assert_eq!(check_infill_output(&clean), Ok(()), "{label}");

            let mut custom = InfillOutputBuilder::new();
            custom.begin_region("obj", 0, &custom_chain());
            push(&mut custom);
            assert_fatal(check_infill_output(&custom), CHAIN, label);
        }
    }

    type SupportPush = fn(&mut SupportOutputBuilder);

    #[test]
    fn support_origins_are_checked() {
        let pushes: [(&str, SupportPush); 3] = [
            ("support", |out| out.push_support_path(path()).unwrap()),
            ("interface", |out| {
                out.push_interface_path(path(), true).unwrap()
            }),
            ("raft", |out| out.push_raft_path(path()).unwrap()),
        ];
        for (label, push) in pushes {
            let mut clean = SupportOutputBuilder::new();
            clean.begin_region("obj", 0, &representable_chain());
            push(&mut clean);
            assert_eq!(check_support_output(&clean), Ok(()), "{label}");

            let mut custom = SupportOutputBuilder::new();
            custom.begin_region("obj", 0, &custom_chain());
            push(&mut custom);
            assert_fatal(check_support_output(&custom), CHAIN, label);
        }
    }

    #[test]
    fn segment_annotations_reject_builtin_key_collision_and_pass_custom_tags() {
        let colliding = HashMap::from([(
            PaintSemantic::Custom("material".to_string()),
            vec![vec![Some(PaintValue::Flag(true))]],
        )]);
        assert_eq!(
            wire_segment_annotations(&colliding),
            Err(ModuleError::fatal(
                COLLIDING_CUSTOM_SEMANTIC_CODE,
                "paint semantic name \"material\" collides with the built-in key \"material\"",
            )),
            "a custom semantic name colliding with a built-in key must be rejected"
        );

        let valid = HashMap::from([(
            PaintSemantic::custom("seam_enforcer").expect("custom semantic key"),
            vec![vec![Some(PaintValue::Flag(true))]],
        )]);
        let wire = wire_segment_annotations(&valid)
            .expect("a non-colliding custom semantic tag crosses the WIT boundary");
        assert_eq!(wire.len(), 1);
        assert!(
            matches!(&wire[0].0, PaintSemantic::Custom(name) if name == "seam_enforcer"),
            "the custom tag must survive the wire conversion: {:?}",
            wire[0].0
        );
        assert_eq!(wire[0].1, vec![vec![Some(WirePaintValue::Flag(true))]]);
    }
}
