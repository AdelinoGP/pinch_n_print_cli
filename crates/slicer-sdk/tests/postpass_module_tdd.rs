//! TDD tests for PostpassModule trait and WIT bindings.
//!
//! These tests verify the API defined in docs/05_module_sdk.md and docs/03_wit_and_manifest.md.
//! Tests lock down trait signatures, postpass types, and output builders.

use slicer_sdk::prelude::*;
use std::collections::HashMap;

// =============================================================================
// Test 1: PostpassModule trait exists with lifecycle methods
// =============================================================================

/// A test module that implements PostpassModule.
struct TestPostpassModule {
    initialized: bool,
}

impl PostpassModule for TestPostpassModule {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Verify ConfigView is accessible
        let _ = config.len();
        Ok(Self { initialized: true })
    }
}

#[test]
fn test_01_postpass_module_trait_exists_with_from_config() {
    // Test that PostpassModule trait can be implemented with from_config
    let config = ConfigView::from_map(HashMap::new());

    let module = TestPostpassModule::from_config(&config).expect("from_config should succeed");
    assert!(module.initialized, "module should be initialized");
}

// =============================================================================
// Test 4: GcodeMoveCmd has required fields
// =============================================================================

#[test]
fn test_04_gcode_move_cmd_has_required_fields() {
    // Per docs/03_wit_and_manifest.md (ir-types.wit):
    // record gcode-move-cmd {
    //     x: option<f32>, y: option<f32>, z: option<f32>,
    //     e: option<f32>, f: option<f32>,
    //     role: extrusion-role,
    // }

    // exhaustive: WIT record test pins every GcodeMoveCmd field
    let cmd = GcodeMoveCmd {
        x: Some(10.0),
        y: Some(20.0),
        z: Some(0.3),
        e: Some(1.5),
        f: Some(1200.0),
        role: ExtrusionRole::OuterWall,
    };

    assert_eq!(cmd.x, Some(10.0));
    assert_eq!(cmd.y, Some(20.0));
    assert_eq!(cmd.z, Some(0.3));
    assert_eq!(cmd.e, Some(1.5));
    assert_eq!(cmd.f, Some(1200.0));
    assert_eq!(cmd.role, ExtrusionRole::OuterWall);
    // Pins `GcodeMoveCmd::new`'s positional parameter order: a swap of any two
    // arguments changes at least one field and fails this comparison.
    assert_eq!(
        GcodeMoveCmd::new(
            Some(10.0),
            Some(20.0),
            Some(0.3),
            Some(1.5),
            Some(1200.0),
            ExtrusionRole::OuterWall,
        ),
        cmd
    );

    // Test with None fields
    let cmd2 = GcodeMoveCmd::new(None, None, None, None, None, ExtrusionRole::InnerWall);
    assert_eq!(cmd2.x, None);
    assert_eq!(cmd2.role, ExtrusionRole::InnerWall);
}

// =============================================================================
// GcodeOutputBuilder: every push converts to its exact output command
// =============================================================================

#[test]
fn gcode_output_builder_converts_every_push_payload() {
    let mut builder = GcodeOutputBuilder::new();

    assert!(builder
        .push_move(GcodeMoveCmd::new(
            Some(10.0),
            Some(20.0),
            Some(0.3),
            Some(1.5),
            Some(1200.0),
            ExtrusionRole::OuterWall,
        ))
        .is_ok());
    assert!(builder
        .push_move(GcodeMoveCmd::new(
            Some(42.0),
            None,
            Some(0.2),
            Some(0.8),
            Some(1800.0),
            ExtrusionRole::InnerWall,
        ))
        .is_ok());
    assert!(builder
        .push_move(GcodeMoveCmd::new(
            None,
            None,
            None,
            None,
            None,
            ExtrusionRole::InnerWall,
        ))
        .is_ok());
    assert!(builder
        .push_retract(1.0, 30.0, slicer_ir::RetractMode::Gcode)
        .is_ok());
    assert!(builder
        .push_unretract(1.0, 30.0, slicer_ir::RetractMode::Gcode)
        .is_ok());
    assert!(builder.push_fan_speed(255).is_ok());
    assert!(builder.push_temperature(0, 210.0, true).is_ok());
    assert!(builder.push_tool_change(0, 0, 1).is_ok());
    assert!(builder.push_tool_change(5, 1, 2).is_ok());
    assert!(builder.push_comment("layer change".to_string()).is_ok());
    assert!(builder.push_raw("G28 ; home all axes".to_string()).is_ok());
    assert!(builder.push_z_hop(3, 0.4).is_ok());

    let expected = vec![
        GcodeOutputCommand::Command(GcodeCommand::Move {
            x: Some(10.0),
            y: Some(20.0),
            z: Some(0.3),
            e: Some(1.5),
            f: Some(1200.0),
            role: ExtrusionRole::OuterWall,
        }),
        GcodeOutputCommand::Command(GcodeCommand::Move {
            x: Some(42.0),
            y: None,
            z: Some(0.2),
            e: Some(0.8),
            f: Some(1800.0),
            role: ExtrusionRole::InnerWall,
        }),
        GcodeOutputCommand::Command(GcodeCommand::Move {
            x: None,
            y: None,
            z: None,
            e: None,
            f: None,
            role: ExtrusionRole::InnerWall,
        }),
        GcodeOutputCommand::Command(GcodeCommand::Retract {
            length: 1.0,
            speed: 30.0,
            mode: slicer_ir::RetractMode::Gcode,
        }),
        GcodeOutputCommand::Command(GcodeCommand::Unretract {
            length: 1.0,
            speed: 30.0,
            mode: slicer_ir::RetractMode::Gcode,
        }),
        GcodeOutputCommand::Command(GcodeCommand::FanSpeed { value: 255 }),
        GcodeOutputCommand::Command(GcodeCommand::Temperature {
            tool: 0,
            celsius: 210.0,
            wait: true,
        }),
        GcodeOutputCommand::Command(GcodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        }),
        GcodeOutputCommand::Command(GcodeCommand::ToolChange {
            after_entity_index: 5,
            from: 1,
            to: 2,
        }),
        GcodeOutputCommand::Command(GcodeCommand::Comment {
            text: "layer change".to_string(),
        }),
        GcodeOutputCommand::Command(GcodeCommand::Raw {
            text: "G28 ; home all axes".to_string(),
        }),
        GcodeOutputCommand::ZHop {
            after_entity_index: 3,
            hop_height: 0.4,
        },
    ];

    assert_eq!(builder.commands(), expected.as_slice());
}

// =============================================================================
// PostpassModule stage signatures: one waived compile witness per world
// =============================================================================

struct AllStagesPostpassModule;

impl PostpassModule for AllStagesPostpassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_gcode_postprocess(
        &self,
        _commands: &[GcodeCommand],
        _output: &mut GcodeOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        Ok(())
    }

    fn run_text_postprocess(
        &self,
        gcode_text: &str,
        _config: &ConfigView,
    ) -> Result<String, ModuleError> {
        Ok(gcode_text.to_string())
    }
}

// test-quality: compile witness — SDK-local check that PostpassModule::run_gcode_postprocess and PostpassModule::run_text_postprocess (WIT exports gcode-postprocess.run, text-postprocess.run) are implementable and callable with SDK-constructible arguments
#[test]
fn postpass_module_stage_signatures_match_wit() {
    let config = ConfigView::from_map(HashMap::new());
    let module = AllStagesPostpassModule::from_config(&config).unwrap();
    let commands = vec![
        GcodeCommand::Move {
            x: Some(10.0),
            y: Some(20.0),
            z: Some(0.3),
            e: Some(1.5),
            f: Some(1200.0),
            role: ExtrusionRole::OuterWall,
        },
        GcodeCommand::Comment {
            text: "layer change".to_string(),
        },
    ];
    let mut output = GcodeOutputBuilder::new();
    assert!(module
        .run_gcode_postprocess(&commands, &mut output, &config)
        .is_ok());

    let input = "G28\nG1 X10 Y20\n";
    assert!(module.run_text_postprocess(input, &config).is_ok());
}

// =============================================================================
// Test 14: Default implementations exist for both run methods
// =============================================================================

struct MinimalPostpassModule;

impl PostpassModule for MinimalPostpassModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }
    // Both run_gcode_postprocess and run_text_postprocess have default implementations
}

#[test]
fn test_14_default_implementations_exist() {
    let config = ConfigView::from_map(HashMap::new());
    let module = MinimalPostpassModule::from_config(&config).unwrap();
    let commands = vec![GcodeCommand::Raw {
        text: "G28".to_string(),
    }];
    let mut gcode_output = GcodeOutputBuilder::new();

    // Default gcode postprocess should succeed (no-op) and write nothing
    let gcode_result = module.run_gcode_postprocess(&commands, &mut gcode_output, &config);
    assert!(gcode_result.is_ok());
    assert!(gcode_output.commands().is_empty());

    // Default text postprocess should return input unchanged
    let text_result = module.run_text_postprocess("G28\n", &config);
    assert!(text_result.is_ok());
    assert_eq!(text_result.unwrap(), "G28\n");
}

// =============================================================================
// Test 15: All postpass types are accessible via slicer_sdk::prelude::*
// =============================================================================

// KEEP-review (sdk-module-contracts): a dropped or renamed prelude re-export of the PostpassModule trait or postpass command/output types would surface only as downstream module compile errors; this test is the SDK-local witness
// test-quality: compile witness — sole compile check that slicer_sdk::prelude re-exports the PostpassModule trait and the postpass command/output types
#[test]
fn test_15_prelude_exports_all_postpass_types() {
    // Verify all postpass types are accessible via prelude
    fn _check_types() {
        // PostpassModule is a trait, so we check it via a function signature
        fn _takes_postpass_module<T: PostpassModule>(_: T) {}

        let _: GcodeCommand;
        let _: GcodeOutputCommand;
        let _: GcodeOutputBuilder;
        let _: GcodeMoveCmd;
    }
}

// KEEP-review (sdk-module-contracts): a prelude re-export that resolves but is no longer constructible from outside the crate (private field, changed type) would surface only as downstream module compile errors; this test is the SDK-local witness
// test-quality: compile witness — sole compile check that the slicer_sdk::prelude postpass command/output types are constructible from their re-exported paths
#[test]
fn test_15b_prelude_types_are_constructible() {
    // Verify types can be constructed via prelude imports
    let _command = GcodeCommand::Retract {
        length: 1.0,
        speed: 30.0,
        mode: slicer_ir::RetractMode::Gcode,
    };
    let _output_command = GcodeOutputCommand::ZHop {
        after_entity_index: 0,
        hop_height: 0.2,
    };
    let _builder = GcodeOutputBuilder::new();
    let _cmd = GcodeMoveCmd::new(None, None, None, None, None, ExtrusionRole::OuterWall);
}
