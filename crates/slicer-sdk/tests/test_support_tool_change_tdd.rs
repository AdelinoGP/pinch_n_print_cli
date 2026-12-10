//! TDD tests for the `tool_change` freestanding fixture helper.

use slicer_ir::ToolChange;
use slicer_sdk::test_prelude::*;

/// Every argument lands in its own named field: a swap of any two arguments
/// fails on the `(11, 3, 7)` row, where all three values are distinct.
#[test]
fn tool_change_threads_every_argument_into_its_field() {
    for (after_entity_index, from_tool, to_tool) in
        [(5u32, 0u32, 3u32), (0, 0, 1), (42, 0, 7), (11, 3, 7)]
    {
        assert_eq!(
            tool_change(after_entity_index, from_tool, to_tool),
            ToolChange {
                after_entity_index,
                from_tool,
                to_tool,
            },
            "input tuple ({after_entity_index}, {from_tool}, {to_tool}) must thread each argument into its own field"
        );
    }
}
