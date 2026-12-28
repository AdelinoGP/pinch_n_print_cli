#![allow(missing_docs)]

//! Packet 36 AC-6(a): the real `pressure-equalizer.wasm` component (a
//! `slicer:root/gcode-postprocess-plugin` component) matches native execution
//! through `PostPass::GCodePostProcess`, and the cached `GCodeEmit` estimate is
//! invalidated exactly when the smoother is active.
//!
//! The stream is the AC-3 transition fixture: two fast `OuterWall` moves
//! (300 mm³/min) into two slow `SparseInfill` moves (60 mm³/min), which the
//! limiter splits into eight retimed segments.

use std::sync::Arc;

use pressure_equalizer::PressureEqualizer;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand, MeshIR, SemVer, StageId};
use slicer_runtime::{Blackboard, PostpassStageInput, PostpassStageRunner};

use crate::common::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};

fn semver() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

fn wasm_path() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/pressure-equalizer/pressure-equalizer.wasm")
}

fn config(slope: f64) -> Arc<ConfigView> {
    Arc::new(ConfigView::from_map(
        [
            (
                "max_volumetric_extrusion_rate_slope".into(),
                ConfigValue::Float(slope),
            ),
            (
                "max_volumetric_extrusion_rate_slope_segment_length".into(),
                ConfigValue::Float(3.0),
            ),
            (
                "extrusion_rate_smoothing_external_perimeter_only".into(),
                ConfigValue::Bool(false),
            ),
        ]
        .into_iter()
        .collect(),
    ))
}

fn extrude(x: f32, e: f32, f: f32, role: ExtrusionRole) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(x),
        y: Some(0.0),
        z: Some(0.2),
        e: Some(e),
        f: Some(f),
        role,
    }
}

fn transition_commands() -> Vec<GCodeCommand> {
    vec![
        GCodeCommand::ExtrusionMode { absolute: false },
        extrude(10.0, 1.0, 3000.0, ExtrusionRole::OuterWall),
        extrude(20.0, 2.0, 3000.0, ExtrusionRole::OuterWall),
        extrude(21.0, 2.1, 600.0, ExtrusionRole::SparseInfill),
        extrude(22.0, 2.2, 600.0, ExtrusionRole::SparseInfill),
        GCodeCommand::FanSpeed { value: 255 },
    ]
}

fn run_both_legs(
    slope: f64,
) -> (
    slicer_ir::PostpassOutput,
    slicer_ir::PostpassOutput,
    Vec<GCodeCommand>,
    Vec<GCodeCommand>,
) {
    let cfg = config(slope);
    let blackboard = Blackboard::new(Arc::new(MeshIR::default()), 0);
    let stage: StageId = "PostPass::GCodePostProcess".into();
    let mut native_commands = transition_commands();
    let mut wasm_commands = transition_commands();
    let (native, wasm) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.pressure-equalizer".into(),
            wasm_path: wasm_path(),
            stage: stage.clone(),
            version: semver(),
            min_ir_schema: semver(),
            max_ir_schema: SemVer {
                major: 5,
                minor: 0,
                patch: 0,
            },
            tier: slicer_schema::TIER_POSTPASS.into(),
            claims: Vec::new(),
            config: Arc::clone(&cfg),
            native_entry: PressureEqualizer::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let native = PostpassStageRunner::run_gcode_postprocess(
                dispatcher,
                &stage,
                native_live,
                PostpassStageInput {
                    mesh: blackboard.mesh().clone(),
                    _phantom: std::marker::PhantomData,
                },
                &mut native_commands,
            )
            .expect("native gcode postprocess dispatch");
            let wasm = PostpassStageRunner::run_gcode_postprocess(
                dispatcher,
                &stage,
                wasm_live,
                PostpassStageInput {
                    mesh: blackboard.mesh().clone(),
                    _phantom: std::marker::PhantomData,
                },
                &mut wasm_commands,
            )
            .expect("wasm gcode postprocess dispatch");
            (native, wasm)
        },
    );
    (native, wasm, native_commands, wasm_commands)
}

#[test]
fn integrated_parity_pressure_equalizer() {
    let (native, wasm, native_commands, wasm_commands) = run_both_legs(5.0);
    assert!(matches!(native, slicer_ir::PostpassOutput::GCodeSuccess));
    assert!(matches!(wasm, slicer_ir::PostpassOutput::GCodeSuccess));

    let moves = |commands: &[GCodeCommand]| -> Vec<(Option<f32>, ExtrusionRole)> {
        commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move { f, role, .. } => Some((*f, role.clone())),
                _ => None,
            })
            .collect()
    };
    // Non-vacuity: the smoothing actually ran on both legs.
    assert_eq!(
        moves(&native_commands).len(),
        8 + 2,
        "two four-segment splits plus the two untouched SparseInfill moves"
    );
    assert_eq!(
        moves(&native_commands),
        moves(&wasm_commands),
        "the component must reproduce the native retiming exactly"
    );
    assert_eq!(native_commands, wasm_commands, "full command parity");

    // The cached `GCodeEmit` estimate is invalidated when the stream changes:
    // `postpass_preserves_kinematics` fingerprints `Move { f }` and the count.
    let before = slicer_runtime::postpass::kinematic_fingerprint(&transition_commands());
    assert!(
        !slicer_runtime::postpass::postpass_preserves_kinematics(&before, &wasm_commands),
        "an active smoother changes F and the move count, so the estimate is stale"
    );

    // AC-2's runtime half: at slope 0 the stage is kinematic-identity.
    let (_, _, _, wasm_identity) = run_both_legs(0.0);
    assert!(
        slicer_runtime::postpass::postpass_preserves_kinematics(&before, &wasm_identity),
        "a disabled equalizer preserves kinematics, so the estimate is reused"
    );
}
