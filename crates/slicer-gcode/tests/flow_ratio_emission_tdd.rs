#![allow(missing_docs)]

//! Packet `orca-feature-gaps_33`: extrusion flow ratios and small-area infill
//! flow compensation at the emitter seam.
//!
//! Every expected value is derived analytically from the canonical
//! `GCode::_extrude` (`GCode.cpp`) arithmetic and the Fritsch-Carlson PCHIP
//! model (`SmallAreaInfillFlowCompensator.cpp` / `PchipInterpolatorHelper.cpp`):
//!
//! - `e_delta = distance * width * height_delta * effective_flow_factor /
//!   filament_area`, where `filament_area = PI * (1.75 / 2)^2`.
//! - `effective_flow_factor = point.flow_factor * role_mult * safc_mult`.
//! - With `width = 0.4`, `height = 0.2`, `length = 10 mm`, the unscaled E delta
//!   is `10 * 0.4 * 0.2 / filament_area`.
//! - Automatic volumetric `F` is `filament_max_volumetric_speed /
//!   (width * height * effective_flow_factor) * 60`.

use std::collections::BTreeMap;

use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitError, GCodeEmitter};
use slicer_ir::resolved_config::DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL;
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig, GCodeCommand, GCodeIR,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, ToolChange,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const Z_FIRST_LAYER: f32 = 0.2;
const LAYER_HEIGHT: f64 = 0.2;
const WIDTH_MM: f32 = 0.4;
const FILAMENT_DIAMETER_MM: f32 = 1.75;
const SEGMENT_MM: f32 = 10.0;
/// `PchipInterpolatorHelper` value at 0.5 mm for the canonical 10-pair model:
/// knots 0.4 -> 0.6145 and 0.6 -> 0.7059, Hermite tangents at 0.4 and 0.6 are
/// 0.5945369024856594 and 0.3472455902306649 (`h = 0.2`).
const PCHIP_AT_0_5_MM: f64 = 0.6663822828063748;

fn filament_area() -> f32 {
    let radius = FILAMENT_DIAMETER_MM * 0.5;
    std::f32::consts::PI * radius * radius
}

/// Analytic expected E delta for one segment, using the same units as the
/// canonical volumetric formula.
fn expected_e(length_mm: f64, factor: f64) -> f64 {
    length_mm * f64::from(WIDTH_MM) * LAYER_HEIGHT * factor / f64::from(filament_area())
}

fn assert_close(actual: f64, expected: f64, label: &str) {
    let tolerance = expected.abs().max(1.0) * 1e-5;
    assert!(
        (actual - expected).abs() <= tolerance,
        "{label}: expected {expected}, got {actual} (tolerance {tolerance})"
    );
}

fn point(x: f32, y: f32, overhang_quartile: Option<u8>) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z: Z_FIRST_LAYER,
        width: WIDTH_MM,
        flow_factor: 1.0,
        overhang_quartile,
        ..Default::default()
    }
}

fn two_point_path(length_mm: f32, overhang: Option<u8>) -> Vec<Point3WithWidth> {
    vec![point(0.0, 0.0, None), point(length_mm, 0.0, overhang)]
}

fn entity(
    entity_id: u64,
    tool: u32,
    role: ExtrusionRole,
    points: Vec<Point3WithWidth>,
    order_lock: Option<u64>,
) -> PrintEntity {
    PrintEntity {
        entity_id,
        tool_index: tool,
        path: ExtrusionPath3D {
            points,
            role: role.clone(),
            order_lock,
            ..extrusion_path3d_base(role.clone())
        },
        region_key: RegionKey {
            region_id: entity_id,
            global_layer_index: 0,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn layer(layer_index: u32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: layer_index,
        z: Z_FIRST_LAYER + layer_index as f32 * LAYER_HEIGHT as f32,
        ordered_entities: entities,
        ..Default::default()
    }
}

fn emit_with(
    config: ResolvedConfig,
    tool_configs: BTreeMap<u32, ResolvedConfig>,
    feedrate: FeedrateConfig,
    layers: &[LayerCollectionIR],
) -> Result<GCodeIR, GCodeEmitError> {
    DefaultGCodeEmitter::new_with_config("flow-ratio-test".to_string(), feedrate)
        .with_resolved_config(config)
        .with_tool_configs(tool_configs)
        .emit_gcode(layers)
}

fn emit_default(
    config: ResolvedConfig,
    layers: &[LayerCollectionIR],
) -> Result<GCodeIR, GCodeEmitError> {
    emit_with(config, BTreeMap::new(), FeedrateConfig::default(), layers)
}

fn config_with(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    // Collinear test paths must retain every vertex so each segment's flow
    // factor is observable; turn simplification off for these fixtures.
    let mut config = ResolvedConfig {
        gcode_resolution: 0.0,
        infill_resolution: 0.0,
        support_resolution: 0.0,
        min_segment_length: 0.0,
        ..ResolvedConfig::default()
    };
    for (key, value) in entries {
        config.extensions.insert((*key).to_owned(), value.clone());
    }
    config
}

fn float(key: &str, value: f64) -> (&str, ConfigValue) {
    (key, ConfigValue::Float(value))
}

fn bool_value(key: &str, value: bool) -> (&str, ConfigValue) {
    (key, ConfigValue::Bool(value))
}

struct ExtrusionDelta {
    role: ExtrusionRole,
    e: f32,
    f: f32,
}

/// Per-segment E deltas (and the move's `F`) in emission order.
fn extrusion_deltas(gcode_ir: &GCodeIR) -> Vec<ExtrusionDelta> {
    let mut last_e = 0.0_f32;
    let mut deltas = Vec::new();
    for command in &gcode_ir.commands {
        if let GCodeCommand::Move {
            e: Some(e_absolute),
            f: Some(f_value),
            role,
            ..
        } = command
        {
            deltas.push(ExtrusionDelta {
                role: role.clone(),
                e: *e_absolute - last_e,
                f: *f_value,
            });
            last_e = *e_absolute;
        }
    }
    deltas
}

fn single_segment_emission(
    config: ResolvedConfig,
    layer_index: u32,
    role: ExtrusionRole,
    length_mm: f32,
    order_lock: Option<u64>,
) -> Result<(f32, f32), GCodeEmitError> {
    let layer = layer(
        layer_index,
        vec![entity(
            1,
            0,
            role.clone(),
            two_point_path(length_mm, None),
            order_lock,
        )],
    );
    let gcode = emit_default(config, &[layer])?;
    let deltas = extrusion_deltas(&gcode);
    assert_eq!(
        deltas.len(),
        1,
        "a two-point entity must yield exactly one extruding segment"
    );
    assert_eq!(deltas[0].role, role);
    Ok((deltas[0].e, deltas[0].f))
}

/// AC-1: default config emits the exact pre-packet E and F literals across a
/// mixed-role fixture.
#[test]
fn default_identity_mixed_roles_emit_unscaled_e_and_f() {
    let roles = [
        (ExtrusionRole::OuterWall, 3600.0_f32),
        (ExtrusionRole::TopSolidInfill, 6000.0),
        (ExtrusionRole::BottomSolidInfill, 6000.0),
        (ExtrusionRole::Brim, 3000.0),
        (ExtrusionRole::GapFill, 1800.0),
    ];
    let entities = roles
        .iter()
        .enumerate()
        .map(|(index, (role, _))| {
            entity(
                index as u64 + 1,
                0,
                role.clone(),
                two_point_path(SEGMENT_MM, None),
                None,
            )
        })
        .collect();
    let gcode = emit_default(ResolvedConfig::default(), &[layer(1, entities)])
        .expect("default mixed-role fixture must emit");
    let deltas = extrusion_deltas(&gcode);
    assert_eq!(
        deltas.len(),
        roles.len(),
        "every mixed-role entity must emit one extrusion segment"
    );
    let expected_e = expected_e(f64::from(SEGMENT_MM), 1.0);
    for (delta, (role, expected_f)) in deltas.iter().zip(roles.iter()) {
        assert_eq!(delta.role, *role, "role order");
        assert_close(
            f64::from(delta.e),
            expected_e,
            &format!("default E for {role:?}"),
        );
        assert_eq!(delta.f, *expected_f, "default F for {role:?}");
    }
}

/// AC-2: `print_flow_ratio` scales every unlocked role regardless of the
/// master gate.
#[test]
fn print_flow_ratio_scales_every_role_unconditionally() {
    let config = config_with(&[float("print_flow_ratio", 0.5)]);
    for role in [
        ExtrusionRole::OuterWall,
        ExtrusionRole::TopSolidInfill,
        ExtrusionRole::SupportMaterial,
        ExtrusionRole::WipeTower,
    ] {
        let (e, _) = single_segment_emission(config.clone(), 0, role.clone(), SEGMENT_MM, None)
            .expect("valid print flow ratio must emit");
        assert_close(
            f64::from(e),
            expected_e(f64::from(SEGMENT_MM), 0.5),
            &format!("print_flow_ratio E for {role:?}"),
        );
    }
}

/// AC-2: per-tool/program `filament_flow_ratio` scales only the matching tool.
#[test]
fn filament_flow_ratio_is_per_tool() {
    let mut tool_0 = ResolvedConfig::default();
    tool_0
        .extensions
        .insert("filament_flow_ratio".to_owned(), ConfigValue::Float(1.0));
    let mut tool_1 = ResolvedConfig::default();
    tool_1
        .extensions
        .insert("filament_flow_ratio".to_owned(), ConfigValue::Float(0.8));
    let mut tool_configs = BTreeMap::new();
    tool_configs.insert(0, tool_0);
    tool_configs.insert(1, tool_1);

    let layer = LayerCollectionIR {
        global_layer_index: 0,
        z: Z_FIRST_LAYER,
        ordered_entities: vec![
            entity(
                1,
                0,
                ExtrusionRole::OuterWall,
                two_point_path(SEGMENT_MM, None),
                None,
            ),
            entity(
                2,
                1,
                ExtrusionRole::InnerWall,
                two_point_path(SEGMENT_MM, None),
                None,
            ),
        ],
        tool_changes: vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }],
        ..Default::default()
    };
    let gcode = emit_with(
        ResolvedConfig::default(),
        tool_configs,
        FeedrateConfig::default(),
        &[layer],
    )
    .expect("two-tool flow fixture must emit");
    let deltas = extrusion_deltas(&gcode);
    assert_eq!(
        deltas.len(),
        2,
        "each tool entity must contribute one extrusion segment"
    );
    assert_eq!(deltas[0].role, ExtrusionRole::OuterWall);
    assert_eq!(deltas[1].role, ExtrusionRole::InnerWall);
    assert_close(
        f64::from(deltas[0].e),
        expected_e(f64::from(SEGMENT_MM), 1.0),
        "tool 0 E uses filament_flow_ratio 1.0",
    );
    assert_close(
        f64::from(deltas[1].e),
        expected_e(f64::from(SEGMENT_MM), 0.8),
        "tool 1 E uses filament_flow_ratio 0.8",
    );
}

/// AC-2: unconditional role ratios apply even with `set_other_flow_ratios`
/// false, each to its own role only.
#[test]
fn unconditional_role_ratios_scale_only_their_roles() {
    let cases = [
        (
            "top_solid_infill_flow_ratio",
            ExtrusionRole::TopSolidInfill,
            ExtrusionRole::OuterWall,
        ),
        (
            "bottom_solid_infill_flow_ratio",
            ExtrusionRole::BottomSolidInfill,
            ExtrusionRole::SparseInfill,
        ),
        ("brim_flow_ratio", ExtrusionRole::Brim, ExtrusionRole::Skirt),
    ];
    for (key, target, control) in cases {
        let config = config_with(&[float(key, 0.5), bool_value("set_other_flow_ratios", false)]);
        let (target_e, _) =
            single_segment_emission(config.clone(), 0, target.clone(), SEGMENT_MM, None)
                .expect("valid unconditional ratio must emit");
        assert_close(
            f64::from(target_e),
            expected_e(f64::from(SEGMENT_MM), 0.5),
            &format!("{key} must scale {target:?}"),
        );
        let (control_e, _) = single_segment_emission(config, 0, control.clone(), SEGMENT_MM, None)
            .expect("control role must emit");
        assert_close(
            f64::from(control_e),
            expected_e(f64::from(SEGMENT_MM), 1.0),
            &format!("{key} must leave {control:?} unscaled"),
        );
    }
}

/// AC-3: with the master gate false every gated ratio is inert; with it true
/// each ratio scales only its matching role.
#[test]
fn gated_role_ratios_require_master_gate_and_match_only_their_role() {
    // (ratio key, target role, control role, overhang-marked target point?)
    let cases = [
        (
            "outer_wall_flow_ratio",
            ExtrusionRole::OuterWall,
            ExtrusionRole::InnerWall,
            false,
        ),
        (
            "inner_wall_flow_ratio",
            ExtrusionRole::InnerWall,
            ExtrusionRole::OuterWall,
            false,
        ),
        (
            "overhang_flow_ratio",
            ExtrusionRole::OverhangPerimeter,
            ExtrusionRole::OuterWall,
            false,
        ),
        (
            "sparse_infill_flow_ratio",
            ExtrusionRole::SparseInfill,
            ExtrusionRole::InternalSolidInfill,
            false,
        ),
        (
            "internal_solid_infill_flow_ratio",
            ExtrusionRole::InternalSolidInfill,
            ExtrusionRole::SparseInfill,
            false,
        ),
        (
            "gap_fill_flow_ratio",
            ExtrusionRole::GapFill,
            ExtrusionRole::OuterWall,
            false,
        ),
        (
            "support_flow_ratio",
            ExtrusionRole::SupportMaterial,
            ExtrusionRole::OuterWall,
            false,
        ),
        (
            "support_interface_flow_ratio",
            ExtrusionRole::SupportInterface,
            ExtrusionRole::OuterWall,
            false,
        ),
        (
            "support_interface_flow_ratio",
            ExtrusionRole::SupportBaseInterface,
            ExtrusionRole::OuterWall,
            false,
        ),
    ];
    for (key, target, control, overhang) in cases {
        let overhang_mark = overhang.then_some(2);
        // Gate false: target role keeps the unscaled factor even when the ratio
        // is 0.5. For overhang, point.overhang_quartile Some(_) is present but
        // the master gate is off.
        let gate_off_config = config_with(&[
            float(key, 0.5),
            bool_value("set_other_flow_ratios", false),
            float("overhang_flow_ratio", 0.5),
        ]);
        let gate_off_layer = layer(
            0,
            vec![entity(
                1,
                0,
                target.clone(),
                two_point_path(SEGMENT_MM, overhang_mark),
                None,
            )],
        );
        let gate_off_gcode =
            emit_default(gate_off_config, &[gate_off_layer]).expect("gate-off fixture must emit");
        let gate_off_deltas = extrusion_deltas(&gate_off_gcode);
        assert_eq!(gate_off_deltas.len(), 1);
        assert_close(
            f64::from(gate_off_deltas[0].e),
            expected_e(f64::from(SEGMENT_MM), 1.0),
            &format!("{key} must be inert with set_other_flow_ratios=false"),
        );

        // Gate true: target scales by 0.5, control stays 1.0.
        let gate_on_config = config_with(&[
            float(key, 0.5),
            bool_value("set_other_flow_ratios", true),
            float("overhang_flow_ratio", 0.5),
        ]);
        let target_layer = layer(
            1,
            vec![entity(
                1,
                0,
                target.clone(),
                two_point_path(SEGMENT_MM, overhang_mark),
                None,
            )],
        );
        let target_gcode = emit_default(gate_on_config.clone(), &[target_layer])
            .expect("gate-on target fixture must emit");
        let target_deltas = extrusion_deltas(&target_gcode);
        assert_eq!(target_deltas.len(), 1);
        assert_eq!(target_deltas[0].role, target);
        assert_close(
            f64::from(target_deltas[0].e),
            expected_e(f64::from(SEGMENT_MM), 0.5),
            &format!("{key} must scale {target:?} by 0.5"),
        );

        if overhang {
            // Unmarked wall points on the same role stay at 1.0 while the
            // marked vertex takes 0.5.
            let mixed_layer = layer(
                1,
                vec![entity(
                    1,
                    0,
                    ExtrusionRole::OuterWall,
                    vec![
                        point(0.0, 0.0, None),
                        point(10.0, 0.0, Some(2)),
                        point(20.0, 0.0, None),
                    ],
                    None,
                )],
            );
            let mixed_gcode = emit_default(gate_on_config, &[mixed_layer])
                .expect("mixed overhang fixture must emit");
            let mixed_deltas = extrusion_deltas(&mixed_gcode);
            assert_eq!(
                mixed_deltas.len(),
                2,
                "three points must yield two extruding segments"
            );
            assert_close(
                f64::from(mixed_deltas[0].e),
                expected_e(10.0, 0.5),
                "marked overhang vertex uses overhang_flow_ratio",
            );
            assert_close(
                f64::from(mixed_deltas[1].e),
                expected_e(10.0, 1.0),
                "unmarked wall vertex keeps outer_wall_flow_ratio 1.0",
            );
        } else {
            let control_layer = layer(
                1,
                vec![entity(
                    2,
                    0,
                    control.clone(),
                    two_point_path(SEGMENT_MM, None),
                    None,
                )],
            );
            let control_gcode = emit_default(gate_on_config, &[control_layer])
                .expect("gate-on control fixture must emit");
            let control_deltas = extrusion_deltas(&control_gcode);
            assert_eq!(control_deltas.len(), 1);
            assert_eq!(control_deltas[0].role, control);
            assert_close(
                f64::from(control_deltas[0].e),
                expected_e(f64::from(SEGMENT_MM), 1.0),
                &format!("{key} must leave {control:?} unscaled"),
            );
        }
    }
}

/// AC-4: first-layer modifier compounds with unconditional ratios, excludes
/// Brim and Skirt, leaves layer 1 unscaled, and includes WipeTower.
#[test]
fn first_layer_flow_ratio_compounds_and_excludes_brim_and_skirt() {
    let config = config_with(&[
        bool_value("set_other_flow_ratios", true),
        float("first_layer_flow_ratio", 0.5),
        float("bottom_solid_infill_flow_ratio", 0.8),
    ]);
    let cases = [
        (0, ExtrusionRole::OuterWall, 0.5),
        (0, ExtrusionRole::BottomSolidInfill, 0.4),
        (0, ExtrusionRole::WipeTower, 0.5),
        (0, ExtrusionRole::Brim, 1.0),
        (0, ExtrusionRole::Skirt, 1.0),
        (1, ExtrusionRole::OuterWall, 1.0),
    ];
    for (layer_index, role, factor) in cases {
        let (e, _) =
            single_segment_emission(config.clone(), layer_index, role.clone(), SEGMENT_MM, None)
                .expect("first-layer fixture must emit");
        assert_close(
            f64::from(e),
            expected_e(f64::from(SEGMENT_MM), factor),
            &format!("layer {layer_index} {role:?} factor"),
        );
    }
}

/// Issue 189: `overhang_flow_ratio` belongs to the `OverhangPerimeter` role
/// after the geometric split; classifier marks on OuterWall do not override
/// `outer_wall_flow_ratio`.
#[test]
fn overhang_perimeter_role_takes_overhang_flow_ratio_over_wall_ratios() {
    let config = config_with(&[
        bool_value("set_other_flow_ratios", true),
        float("overhang_flow_ratio", 0.5),
        float("outer_wall_flow_ratio", 1.0),
        float("inner_wall_flow_ratio", 1.0),
    ]);
    let layer = layer(
        0,
        vec![
            entity(
                1,
                0,
                ExtrusionRole::OverhangPerimeter,
                two_point_path(SEGMENT_MM, None),
                None,
            ),
            entity(
                2,
                0,
                ExtrusionRole::OuterWall,
                vec![
                    point(0.0, 10.0, None),
                    point(10.0, 10.0, Some(1)),
                    point(20.0, 10.0, Some(3)),
                ],
                None,
            ),
        ],
    );
    let gcode = emit_default(config, &[layer]).expect("overhang fixture must emit");
    let deltas = extrusion_deltas(&gcode);
    assert_eq!(deltas.len(), 3, "one overhang + two outer segments");
    assert_eq!(deltas[0].role, ExtrusionRole::OverhangPerimeter);
    assert_close(
        f64::from(deltas[0].e),
        expected_e(f64::from(SEGMENT_MM), 0.5),
        "OverhangPerimeter takes overhang_flow_ratio 0.5",
    );
    for (index, delta) in deltas[1..].iter().enumerate() {
        assert_eq!(delta.role, ExtrusionRole::OuterWall);
        assert_close(
            f64::from(delta.e),
            expected_e(10.0, 1.0),
            &format!("marked OuterWall segment {index} keeps outer_wall_flow_ratio"),
        );
    }
}

/// AC-6: the effective flow factor feeds ADR-0072's automatic volumetric
/// feedrate (`flow_factor` argument), not only `E`.
#[test]
fn adr_0072_auto_feedrate_receives_effective_flow_factor() {
    let mut config = ResolvedConfig {
        initial_layer_print_height: 0.25,
        ..Default::default()
    };
    config.extensions.insert(
        "filament_max_volumetric_speed".to_owned(),
        ConfigValue::Float(12.0),
    );
    let feedrate = FeedrateConfig {
        outer_wall_speed: 0.0,
        ..Default::default()
    };
    let path = vec![
        Point3WithWidth {
            x: 0.0,
            y: 0.0,
            z: 0.25,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
        Point3WithWidth {
            x: 10.0,
            y: 0.0,
            z: 0.25,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        },
    ];
    let layer = LayerCollectionIR {
        global_layer_index: 1,
        z: 0.25,
        ordered_entities: vec![entity(1, 0, ExtrusionRole::OuterWall, path, None)],
        ..Default::default()
    };

    let gcode_default = emit_with(
        config.clone(),
        BTreeMap::new(),
        feedrate.clone(),
        std::slice::from_ref(&layer),
    )
    .expect("default auto-speed fixture must emit");
    let default_deltas = extrusion_deltas(&gcode_default);
    assert_eq!(default_deltas.len(), 1);
    assert_eq!(
        default_deltas[0].f, 7200.0,
        "12 / (0.4 * 0.25 * 1.0) * 60 = 7200"
    );

    let mut scaled = config;
    scaled
        .extensions
        .insert("print_flow_ratio".to_owned(), ConfigValue::Float(0.5));
    let gcode_scaled = emit_with(scaled, BTreeMap::new(), feedrate, &[layer])
        .expect("scaled auto-speed fixture must emit");
    let scaled_deltas = extrusion_deltas(&gcode_scaled);
    assert_eq!(scaled_deltas.len(), 1);
    assert_eq!(
        scaled_deltas[0].f, 14400.0,
        "12 / (0.4 * 0.25 * 0.5) * 60 = 14400"
    );
}

/// AC-7: PCHIP small-area infill flow compensation on the three solid roles
/// and identity on every non-solid role.
#[test]
fn small_area_infill_flow_compensation_matches_pchip_on_solid_roles() {
    let config = config_with(&[
        bool_value("small_area_infill_flow_compensation", true),
        (
            "small_area_infill_flow_compensation_model",
            ConfigValue::String(DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL.to_owned()),
        ),
    ]);
    // Segment lengths 0.5, 2.0, 10.0, 12.0 mm along X.
    let points = vec![
        point(0.0, 0.0, None),
        point(0.5, 0.0, None),
        point(2.5, 0.0, None),
        point(12.5, 0.0, None),
        point(24.5, 0.0, None),
    ];
    let segments = [
        (0.5, PCHIP_AT_0_5_MM),
        (2.0, 0.8889),
        (10.0, 1.0),
        (12.0, 1.0),
    ];
    for role in [
        ExtrusionRole::InternalSolidInfill,
        ExtrusionRole::TopSolidInfill,
        ExtrusionRole::BottomSolidInfill,
    ] {
        let layer = layer(0, vec![entity(1, 0, role.clone(), points.clone(), None)]);
        let gcode = emit_default(config.clone(), &[layer]).expect("SAFC fixture must emit");
        let deltas = extrusion_deltas(&gcode);
        assert_eq!(
            deltas.len(),
            segments.len(),
            "five points must yield four segments for {role:?}"
        );
        for (delta, (length, factor)) in deltas.iter().zip(segments) {
            assert_close(
                f64::from(delta.e),
                expected_e(length, factor),
                &format!("SAFC {role:?} at {length} mm"),
            );
        }
    }

    // Non-solid role with the same short 0.5 mm segment stays unscaled.
    let non_solid_layer = layer(
        0,
        vec![entity(
            1,
            0,
            ExtrusionRole::OuterWall,
            vec![point(0.0, 0.0, None), point(0.5, 0.0, None)],
            None,
        )],
    );
    let non_solid_gcode =
        emit_default(config.clone(), &[non_solid_layer]).expect("non-solid fixture must emit");
    let non_solid_deltas = extrusion_deltas(&non_solid_gcode);
    assert_eq!(non_solid_deltas.len(), 1);
    assert_close(
        f64::from(non_solid_deltas[0].e),
        expected_e(0.5, 1.0),
        "non-solid role must not receive SAFC",
    );

    // AC-7 also covers the default model when the key is absent entirely.
    let default_model_config =
        config_with(&[bool_value("small_area_infill_flow_compensation", true)]);
    let default_model_layer = layer(
        0,
        vec![entity(
            1,
            0,
            ExtrusionRole::InternalSolidInfill,
            vec![point(0.0, 0.0, None), point(0.5, 0.0, None)],
            None,
        )],
    );
    let default_model_gcode = emit_default(default_model_config, &[default_model_layer])
        .expect("default SAFC model fixture must emit");
    let default_model_deltas = extrusion_deltas(&default_model_gcode);
    assert_eq!(default_model_deltas.len(), 1);
    assert_close(
        f64::from(default_model_deltas[0].e),
        expected_e(0.5, PCHIP_AT_0_5_MM),
        "default model must match the canonical ten-pair PCHIP curve",
    );
}

/// AC-N1: out-of-range ratios, a mistyped master gate, and malformed SAFC
/// models fail loudly with an error naming the key.
#[test]
fn invalid_ratio_bounds_and_malformed_safc_fail_closed_naming_key() {
    let ratio_keys = [
        "print_flow_ratio",
        "filament_flow_ratio",
        "top_solid_infill_flow_ratio",
        "bottom_solid_infill_flow_ratio",
        "brim_flow_ratio",
        "outer_wall_flow_ratio",
        "inner_wall_flow_ratio",
        "overhang_flow_ratio",
        "sparse_infill_flow_ratio",
        "internal_solid_infill_flow_ratio",
        "gap_fill_flow_ratio",
        "support_flow_ratio",
        "support_interface_flow_ratio",
        "first_layer_flow_ratio",
    ];
    for key in ratio_keys {
        for bad in [-0.1_f64, 2.1] {
            let config = config_with(&[float(key, bad)]);
            let fixture_layer = layer(
                0,
                vec![entity(
                    1,
                    0,
                    ExtrusionRole::OuterWall,
                    two_point_path(SEGMENT_MM, None),
                    None,
                )],
            );
            match emit_default(config, &[fixture_layer]) {
                Err(GCodeEmitError::Config(message)) => assert!(
                    message.contains(key),
                    "error for {key}={bad} must name the key, got {message:?}"
                ),
                other => panic!("expected Config error for {key}={bad}, got {other:?}"),
            }
        }
    }
    // print_flow_ratio also has the tighter canonical lower bound 0.01.
    let config = config_with(&[float("print_flow_ratio", 0.0)]);
    let fixture_layer = layer(
        0,
        vec![entity(
            1,
            0,
            ExtrusionRole::OuterWall,
            two_point_path(SEGMENT_MM, None),
            None,
        )],
    );
    match emit_default(config, &[fixture_layer]) {
        Err(GCodeEmitError::Config(message)) => assert!(
            message.contains("print_flow_ratio"),
            "print_flow_ratio = 0.0 error must name the key, got {message:?}"
        ),
        other => panic!("expected Config error for print_flow_ratio=0.0, got {other:?}"),
    }

    // set_other_flow_ratios = "yes" is a type error, not a truthy bool.
    let mistyped = config_with(&[(
        "set_other_flow_ratios",
        ConfigValue::String("yes".to_owned()),
    )]);
    let fixture_layer = layer(
        0,
        vec![entity(
            1,
            0,
            ExtrusionRole::OuterWall,
            two_point_path(SEGMENT_MM, None),
            None,
        )],
    );
    match emit_default(mistyped, &[fixture_layer]) {
        Err(GCodeEmitError::Config(message)) => assert!(
            message.contains("set_other_flow_ratios"),
            "mistyped gate error must name the key, got {message:?}"
        ),
        other => panic!("expected Config error for mistyped gate, got {other:?}"),
    }

    // Malformed SAFC models: first length != 0, non-increasing lengths,
    // non-increasing factors, final factor != 1.0, non-numeric line.
    let malformed_models = [
        "0.5,0\n10,1",
        "0,0\n0.5,0.5\n0.4,1",
        "0,0\n1,0.5\n2,0.5",
        "0,0\n10,0.9",
        "0,0\nabc,1",
    ];
    for model in malformed_models {
        let config = config_with(&[
            bool_value("small_area_infill_flow_compensation", true),
            (
                "small_area_infill_flow_compensation_model",
                ConfigValue::String(model.to_owned()),
            ),
        ]);
        let fixture_layer = layer(
            0,
            vec![entity(
                1,
                0,
                ExtrusionRole::InternalSolidInfill,
                two_point_path(SEGMENT_MM, None),
                None,
            )],
        );
        match emit_default(config, &[fixture_layer]) {
            Err(GCodeEmitError::Config(message)) => assert!(
                message.contains("small_area_infill_flow_compensation_model"),
                "malformed model {model:?} must name the key, got {message:?}"
            ),
            other => panic!("expected Config error for model {model:?}, got {other:?}"),
        }
    }
}

/// AC-N2: an `order_lock: Some(_)` entity emits unscaled E and F even with
/// every ratio at 0.5, the master gate on, and SAFC enabled; the adjacent
/// unlocked entity scales.
#[test]
fn order_locked_entity_bypasses_all_ratio_scaling() {
    let config = config_with(&[
        float("print_flow_ratio", 0.5),
        float("filament_flow_ratio", 0.5),
        bool_value("set_other_flow_ratios", true),
        float("internal_solid_infill_flow_ratio", 0.5),
        float("first_layer_flow_ratio", 0.5),
        bool_value("small_area_infill_flow_compensation", true),
    ]);
    let feedrate = FeedrateConfig {
        internal_solid_infill_speed: 0.0,
        ..Default::default()
    };
    let mut full_config = config;
    full_config.extensions.insert(
        "filament_max_volumetric_speed".to_owned(),
        ConfigValue::Float(12.0),
    );
    let layer = layer(
        1,
        vec![
            entity(
                1,
                0,
                ExtrusionRole::InternalSolidInfill,
                vec![point(0.0, 0.0, None), point(0.5, 0.0, None)],
                Some(1),
            ),
            entity(
                2,
                0,
                ExtrusionRole::InternalSolidInfill,
                vec![point(0.0, 5.0, None), point(0.5, 5.0, None)],
                None,
            ),
        ],
    );
    let gcode = emit_with(full_config, BTreeMap::new(), feedrate, &[layer])
        .expect("order-lock fixture must emit");
    let deltas = extrusion_deltas(&gcode);
    assert_eq!(deltas.len(), 2, "both entities must extrude one segment");
    // Locked segment: flow_factor 1.0 -> E unscaled, auto F from 0.4*0.2*1.0.
    assert_close(
        f64::from(deltas[0].e),
        expected_e(0.5, 1.0),
        "locked segment E is unscaled",
    );
    assert_eq!(deltas[0].f, 9000.0, "locked segment F is unscaled");
    // Unlocked segment on layer 1: 0.5^3 ratio chain (print, filament,
    // internal-solid; first_layer_flow_ratio is layer-0 only) * PCHIP(0.5 mm).
    let unlocked_factor = 0.5_f64.powi(3) * PCHIP_AT_0_5_MM;
    assert_close(
        f64::from(deltas[1].e),
        expected_e(0.5, unlocked_factor),
        "unlocked segment E scales",
    );
    let expected_unlocked_f = 12.0 / (0.4 * 0.2 * unlocked_factor) * 60.0;
    assert_close(
        f64::from(deltas[1].f),
        expected_unlocked_f,
        "unlocked segment F uses the effective flow factor",
    );
    assert!(
        deltas[1].f > deltas[0].f * 2.0,
        "smaller effective flow must raise the automatic volumetric F"
    );
}
