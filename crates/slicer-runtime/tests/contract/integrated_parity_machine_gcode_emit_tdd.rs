#![allow(missing_docs)]

use std::sync::Arc;

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{ConfigValue, ConfigView, GCodeCommand, MeshIR, SemVer, StageId};
use slicer_runtime::{Blackboard, PostpassStageInput, PostpassStageRunner};

use crate::common::{
    integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec},
    parity_invariants,
};

#[test]
fn integrated_parity_machine_gcode_emit() {
    let config = Arc::new(ConfigView::from_map(
        [
            (
                "machine_start_gcode".into(),
                ConfigValue::String("START".into()),
            ),
            (
                "machine_end_gcode".into(),
                ConfigValue::String("END".into()),
            ),
            // Declared required reads since the guest's config-literal
            // fallbacks migrated to `require_int` (machine-gcode-emit.toml
            // manifest defaults).
            (
                "bed_temperature_initial_layer_single".into(),
                ConfigValue::Int(60),
            ),
            (
                "nozzle_temperature_initial_layer".into(),
                ConfigValue::Int(215),
            ),
            // Packet 59 (AC-10): the by-object transition site is exercised in
            // both editions. The module derives `current_object_idx` and the
            // nozzle/bed writers from the stream, so the template alone is
            // enough; the two markers below arm the splice.
            (
                "printing_by_object_gcode".into(),
                ConfigValue::String("M117 obj [current_object_idx]".into()),
            ),
        ]
        .into_iter()
        .collect(),
    ));
    let wasm_bb = Blackboard::new(Arc::new(MeshIR::default()), 1);
    let native_bb = Blackboard::new(Arc::new(MeshIR::default()), 1);
    let wasm_input = PostpassStageInput {
        mesh: wasm_bb.mesh().clone(),
        _phantom: std::marker::PhantomData,
    };
    let native_input = PostpassStageInput {
        mesh: native_bb.mesh().clone(),
        _phantom: std::marker::PhantomData,
    };
    let stage: StageId = "PostPass::GCodePostProcess".to_string();
    // Packet 59 (AC-10): two `;OBJECT:` markers arm `ByObjectTransition`, so
    // the guest and the integrated native module both run the inter-object
    // splice (`M104`/`M140` writers + `printing_by_object_gcode`).
    let initial_commands: Vec<GCodeCommand> = vec![
        GCodeCommand::FanSpeed { value: 255 },
        GCodeCommand::Raw {
            text: ";OBJECT:cube#0".into(),
        },
        GCodeCommand::Raw {
            text: ";OBJECT:cube#1".into(),
        },
    ];
    let mut wasm_commands: Vec<GCodeCommand> = initial_commands.clone();
    let mut native_commands: Vec<GCodeCommand> = initial_commands;
    let (native, wasm) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.machine-gcode-emit".into(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../modules/core-modules/machine-gcode-emit/machine-gcode-emit.wasm"),
            stage: stage.clone(),
            version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            min_ir_schema: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            max_ir_schema: SemVer {
                major: 2,
                minor: 0,
                patch: 0,
            },
            tier: String::new(),
            claims: Vec::new(),
            config: Arc::clone(&config),
            native_entry: MachineGcodeEmit::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let native = PostpassStageRunner::run_gcode_postprocess(
                dispatcher,
                &stage,
                native_live,
                native_input,
                &mut native_commands,
            )
            .expect("native dispatch");
            let wasm = PostpassStageRunner::run_gcode_postprocess(
                dispatcher,
                &stage,
                wasm_live,
                wasm_input,
                &mut wasm_commands,
            )
            .expect("wasm dispatch");
            (native, wasm)
        },
    );
    assert!(matches!(wasm, slicer_ir::PostpassOutput::GCodeSuccess));
    assert!(matches!(native, slicer_ir::PostpassOutput::GCodeSuccess));
    assert!(
        !wasm_commands.is_empty() && !native_commands.is_empty(),
        "the gcode transport must be exercised (nonempty output)"
    );
    // Non-vacuity: the two markers must arm the transition splice in **both**
    // editions, so structural parity below covers the new branch rather than
    // an untouched stream.
    for (label, commands) in [("native", &native_commands), ("wasm", &wasm_commands)] {
        let raws: Vec<&str> = commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Raw { text } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            raws.iter().filter(|text| **text == "M117 obj 1").count(),
            1,
            "the {label} edition must render printing_by_object_gcode once at the transition; \
             raw commands were {raws:?}"
        );
        assert!(
            raws.contains(&"M104 S215 ; set nozzle temperature"),
            "the {label} edition must emit the single-extruder nozzle line at the transition; \
             raw commands were {raws:?}"
        );
    }
    parity_invariants::assert_gcode_sequence_parity_structural(
        &native_commands,
        &wasm_commands,
        parity_invariants::ParityTolerance {
            coord_mm: 1e-3,
            ..Default::default()
        },
    )
    .expect("native and wasm gcode parity");
}
