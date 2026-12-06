//! TDD test for `reset_global_state()` clearing the per-thread mesh source.
//!
//! `slicer-sdk` test_support does not depend on `slicer-macros`, so we cannot
//! use `#[module_test]` here. We emulate the contract instead: the test calls
//! `slicer_sdk::test_support::reset_global_state()` — exactly what the macro
//! emits — and asserts the post-reset behavior.
//!
//! The test is self-contained on its own thread: it installs a mock mesh
//! source, asserts `raycast_z_down` observes `Some(7.0)`, calls
//! `reset_global_state()`, and asserts `raycast_z_down` now returns `None`.

use slicer_sdk::test_support::mock_host::MockHost;

fn reset() {
    slicer_sdk::test_support::reset_global_state();
}

#[test]
fn _b_second_test_sees_cleared_state_after_reset() {
    // Step 1 — install a mesh source on *this* thread and confirm it takes
    // effect, so the reset assertion below cannot pass vacuously.
    MockHost::new().with_raycast_hit(Some(7.0)).install();
    assert_eq!(
        slicer_sdk::host::raycast_z_down("obj-x", 0.0, 0.0, 0.0),
        Some(7.0_f32),
        "precondition: install must take effect"
    );

    // Step 2 — call reset_global_state() exactly as #[module_test] does at
    // the start of every test.
    reset();

    // Step 3 — after reset, the mesh source must be gone (None).
    assert_eq!(
        slicer_sdk::host::raycast_z_down("obj-x", 0.0, 0.0, 0.0),
        None,
        "reset_global_state must clear the per-thread mesh source"
    );
}
