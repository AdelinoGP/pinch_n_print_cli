#![allow(missing_docs)]

//! Packet 62 AC-17: the real `fan-mover.wasm` output equals the native
//! `FanMover` output on the AC-15 text.

use std::sync::Arc;

use fan_mover::FanMover;
use slicer_ir::{ConfigValue, ConfigView, PostpassOutput, SemVer, StageId};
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
        .join("../../modules/core-modules/fan-mover/fan-mover.wasm")
}

#[test]
fn integrated_parity_fan_mover() {
    let config = Arc::new(ConfigView::from_map(
        [
            ("fan_speedup_time".into(), ConfigValue::Float(0.5)),
            ("fan_speedup_overhangs".into(), ConfigValue::Bool(false)),
            ("fan_kickstart".into(), ConfigValue::Float(0.0)),
            ("part_cooling_fan_min_pwm".into(), ConfigValue::Int(0)),
        ]
        .into_iter()
        .collect(),
    ));
    let text = ";LAYER_CHANGE\nG1 F600\nG1 X10 E1\nG1 X20 E2\nM106 S255\n".to_string();
    let stage: StageId = "PostPass::TextPostProcess".into();
    let blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 0);

    let (native, wasm) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.fan-mover".into(),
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
            config: Arc::clone(&config),
            native_entry: FanMover::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let native = PostpassStageRunner::run_text_postprocess(
                dispatcher,
                &stage,
                native_live,
                PostpassStageInput {
                    mesh: blackboard.mesh().clone(),
                    _phantom: std::marker::PhantomData,
                },
                text.clone(),
            )
            .expect("native text postprocess dispatch");
            let wasm = PostpassStageRunner::run_text_postprocess(
                dispatcher,
                &stage,
                wasm_live,
                PostpassStageInput {
                    mesh: blackboard.mesh().clone(),
                    _phantom: std::marker::PhantomData,
                },
                text,
            )
            .expect("wasm text postprocess dispatch");
            (native, wasm)
        },
    );
    let native_text = match native {
        PostpassOutput::TextSuccess { text } => text,
        other => panic!("native expected TextSuccess, got {other:?}"),
    };
    let wasm_text = match wasm {
        PostpassOutput::TextSuccess { text } => text,
        other => panic!("wasm expected TextSuccess, got {other:?}"),
    };
    assert_eq!(
        wasm_text, native_text,
        "wasm TextPostProcess output must equal the native FanMover output"
    );
    assert!(
        native_text.contains("G1 X15.000 E1.50000\nM106 S255\nG1 X20 E2"),
        "the split must be exercised on both legs: {native_text:?}"
    );
}
