//! TDD tests for the `#[module_test]` proc-macro.
//!
//! These tests verify that the macro correctly transforms test functions
//! to automatically set up mock host, install test panic handler, and reset
//! global state between tests, per docs/05_module_sdk.md.
//!
//! The macro expands to fully-qualified calls into
//! `::slicer_sdk::test_support::*`; assertions in this file therefore
//! observe the *effects* of those calls (per-thread log capture install,
//! mesh source clearing, etc.) rather than tracking flags on local stub
//! functions.

use slicer_ir::{BoundingBox3, Point3};
use slicer_macros::module_test;
use slicer_sdk::host::{self, test_support as host_test_support, LogLevel, MeshSource};
use std::cell::Cell;

// ============================================================================
// Test fixtures: a dummy MeshSource used to assert that the macro's
// reset_global_state / mock_host_teardown calls actually clear the
// per-thread mesh source.
// ============================================================================

struct DummyMeshSource;

impl MeshSource for DummyMeshSource {
    fn raycast_z_down(&self, _object_id: &str, _x: f32, _y: f32, _start_z: f32) -> Option<f32> {
        Some(0.0)
    }
    fn surface_normal_at(&self, _object_id: &str, _x: f32, _y: f32, _z: f32) -> Option<Point3> {
        Some(Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        })
    }
    fn object_bounds(&self, _object_id: &str) -> Option<BoundingBox3> {
        Some(BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
        })
    }
}

/// Returns true when the per-thread mesh source is currently installed,
/// observed via `object_bounds()`:`Ok` iff a source is installed.
fn mesh_source_installed() -> bool {
    host::object_bounds("probe").is_ok()
}

// ============================================================================
// Test 1: Macro can be applied to a function
// ============================================================================

#[module_test]
fn test_fn_with_module_test_attribute() {
    host::log_warn("module_test_attribute_marker");
    assert_eq!(
        host_test_support::take_log_messages(),
        vec![(LogLevel::Warn, "module_test_attribute_marker".to_string())],
        "the expanded function must run with SDK log capture installed"
    );
}

// test-quality: compile witness — #[module_test] retains a callable parameterless fn() surface
#[test]
fn test_01_macro_applies_to_function() {
    let expanded: fn() = test_fn_with_module_test_attribute;
    expanded();
}

// ============================================================================
// Test 2: Macro preserves the original function body
// ============================================================================

// The observation flags below are thread-local: the harness also runs each fixture
// standalone on another thread, and that run must not answer for the meta-test's call.
thread_local! {
    static TEST_02_BODY_EXECUTED: Cell<bool> = const { Cell::new(false) };
}

#[module_test]
fn test_fn_body_preservation() {
    // This body should be preserved and executed
    TEST_02_BODY_EXECUTED.set(true);
}

#[test]
fn test_02_macro_preserves_function_body() {
    // Reset the flag
    TEST_02_BODY_EXECUTED.set(false);

    // Call the test function directly
    test_fn_body_preservation();

    // Verify the body was executed
    assert!(
        TEST_02_BODY_EXECUTED.get(),
        "Function body should be preserved and executed"
    );
}

// ============================================================================
// Test 3: Macro generates proper #[test] attribute
// ============================================================================

// Inspect the compiled harness's roster, not source text or direct-callability.

#[module_test]
fn test_03_fn_for_test_attribute_generation() {
    // The harness listing supplies the registration witness; the body checks
    // that the discovered test executes with the SDK host installed.
    host::log_warn("module_test_registration_marker");
    let messages = host_test_support::take_log_messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].1, "module_test_registration_marker");
}

#[test]
fn test_03_macro_generates_test_attribute() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--list", "--format", "terse"])
        .output()
        .expect("list compiled test harness");
    assert!(output.status.success(), "compiled harness listing failed");
    let listing = String::from_utf8(output.stdout).expect("UTF-8 test listing");
    assert!(
        listing
            .lines()
            .any(|line| line == "test_03_fn_for_test_attribute_generation: test"),
        "#[module_test] function must be registered, not merely callable: {listing}"
    );
}

// ============================================================================
// Test 4: Macro generates mock host setup call at start of function
// ============================================================================
//
// Observable behavior: `mock_host_setup()` calls
// `host::test_support::install_log_capture()`, which routes subsequent
// `host::log_*` calls on the same thread into a per-thread buffer rather
// than stderr. Inside the macro-expanded body the buffer is therefore
// installed; emitting a marker and draining it confirms setup ran.

thread_local! {
    static TEST_04_CAPTURED: Cell<bool> = const { Cell::new(false) };
}

#[module_test]
fn test_04_fn_mock_host_setup() {
    host::log_warn("test_04_marker");
    let captured = host_test_support::take_log_messages();
    let saw_marker = captured.iter().any(|(_, msg)| msg == "test_04_marker");
    TEST_04_CAPTURED.set(saw_marker);
}

#[test]
fn test_04_macro_generates_mock_host_setup() {
    TEST_04_CAPTURED.set(false);
    test_04_fn_mock_host_setup();
    assert!(
        TEST_04_CAPTURED.get(),
        "mock_host_setup() must install the per-thread log capture sink so log_warn is captured rather than going to stderr"
    );
}

// ============================================================================
// Test 5: Macro generates mock host teardown call at end of function
// ============================================================================
//
// Observable behavior: the `__SlicerTestGuard` Drop runs
// `mock_host_teardown()`, which calls `take_log_messages()` (which
// itself drains AND uninstalls the per-thread capture sink) and
// `clear_mesh_source()`. After the macro-expanded test returns, both
// per-thread seams must be in their uninstalled state.

#[module_test]
fn test_05_fn_mock_host_teardown() {
    // Install a mesh source inside the body so we can verify that
    // teardown clears it on its way out.
    host_test_support::install_mesh_source(DummyMeshSource);
    assert!(
        mesh_source_installed(),
        "sanity check: dummy mesh source must be observable mid-test"
    );
}

#[test]
fn test_05_macro_generates_mock_host_teardown() {
    // Pre-condition: no mesh source from a prior test should leak in.
    host_test_support::clear_mesh_source();
    assert!(!mesh_source_installed());

    test_05_fn_mock_host_teardown();

    // Post-condition: teardown must have cleared the mesh source the
    // body installed. If teardown were missing, `mesh_source_installed`
    // would still return true here.
    assert!(
        !mesh_source_installed(),
        "mock_host_teardown() must clear the per-thread mesh source"
    );

    // The capture sink should also be uninstalled; verify by emitting
    // a log and draining — `take_log_messages` returns empty when no
    // sink is installed.
    host::log_warn("test_05_post_teardown");
    let drained = host_test_support::take_log_messages();
    assert!(
        drained.is_empty(),
        "after teardown, log_warn should bypass the (uninstalled) capture sink and write to stderr; drained={:?}",
        drained,
    );
}

// ============================================================================
// Test 6: Macro generates panic handler installation
// ============================================================================

// Only the hook installed by `install_panic_handler()` prints the `[captured <level>]`
// prefix: an uncaptured log prints `[<level>]`, and teardown drops captured logs silently.

#[module_test]
#[should_panic(expected = "test_06 deliberate panic")]
fn test_06_fn_panic_handler() {
    host::log_warn("test_06_panic_marker");
    panic!("test_06 deliberate panic");
}

#[test]
fn test_06_macro_generates_panic_handler() {
    // A child process keeps other fixtures' process-global panic hooks out of the observation.
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "test_06_fn_panic_handler",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .output()
        .expect("run the panic-handler fixture in a child harness");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "child harness failed\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stdout.contains("1 passed"),
        "child harness must run exactly the fixture\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
    assert!(
        stderr.contains("[captured warn] test_06_panic_marker"),
        "the macro-installed panic hook must drain captured logs to stderr\nstdout:\n{stdout}\nstderr:\n{stderr}"
    );
}

// ============================================================================
// Test 7: Macro generates global state reset call
// ============================================================================
//
// Observable behavior: `reset_global_state()` calls `take_log_messages`
// (drain) and `clear_mesh_source`. We install a mesh source BEFORE
// invoking the generated test; if the macro's reset call ran, the body
// must observe no mesh source.

// Thread-local is load-bearing here: the standalone run has no source installed on
// its thread, so a shared flag would let it mask a missing reset.
thread_local! {
    static TEST_07_BODY_SAW_NO_MESH_SOURCE: Cell<bool> = const { Cell::new(false) };
}

#[module_test]
fn test_07_fn_global_state_reset() {
    // If reset_global_state ran before the body, the mesh source we
    // installed pre-invocation has been cleared and this is false.
    TEST_07_BODY_SAW_NO_MESH_SOURCE.set(!mesh_source_installed());
}

#[test]
fn test_07_macro_generates_global_state_reset() {
    // Pre-install a mesh source. If the macro emits the documented
    // `reset_global_state()` call, the body will see no source.
    host_test_support::install_mesh_source(DummyMeshSource);
    assert!(mesh_source_installed(), "pre-condition: source installed");

    TEST_07_BODY_SAW_NO_MESH_SOURCE.set(false);
    test_07_fn_global_state_reset();

    assert!(
        TEST_07_BODY_SAW_NO_MESH_SOURCE.get(),
        "reset_global_state() must clear the per-thread mesh source before the body runs"
    );
}

// ============================================================================
// Test 12: A parameterless function stays callable (parameters are a compile error,
// pinned by `module_test_expansion_tests` in `crates/slicer-macros/src/lib.rs`)
// ============================================================================

// test-quality: compile witness — #[module_test] emits a callable parameterless test function
#[test]
fn test_12_parameterless_function_is_callable() {
    // This pins the positive callable surface only.
    let expanded: fn() = test_03_fn_for_test_attribute_generation;
    expanded();
}

// ============================================================================
// Test 13: Test with return type Result<(), E> is supported
// ============================================================================

#[derive(Debug)]
struct TestError;

#[module_test]
fn test_13_fn_result_return() -> Result<(), TestError> {
    // Tests can return Result for better error handling
    Ok(())
}

// test-quality: compile witness — sole check that #[module_test] preserves a Result return type (has_return_type branch of generate_module_test_impl)
#[test]
fn test_13_result_return_type_supported() {
    // Run the test and verify it returns Ok
    let expanded: fn() -> Result<(), TestError> = test_13_fn_result_return;
    let result = expanded();
    assert!(result.is_ok(), "Test with Result return should succeed");
}

// ============================================================================
// Test 14: Module state isolation between tests
// ============================================================================

// Thread-local: the harness also runs the fixture standalone on another thread, and
// that run must not satisfy the meta-test's population check.
thread_local! {
    static TEST_14_A_SAW_SOURCE: Cell<bool> = const { Cell::new(false) };
}

#[module_test]
#[should_panic(expected = "test_14 deliberate panic")]
fn test_14_fn_a_modifies_state() {
    host_test_support::install_mesh_source(DummyMeshSource);
    TEST_14_A_SAW_SOURCE.set(mesh_source_installed());
    panic!("test_14 deliberate panic");
}

#[test]
fn test_14_state_isolation() {
    TEST_14_A_SAW_SOURCE.set(false);

    assert!(
        std::panic::catch_unwind(test_14_fn_a_modifies_state).is_err(),
        "panic seam: the fixture must unwind through the expanded #[module_test] body"
    );
    assert!(
        TEST_14_A_SAW_SOURCE.get(),
        "mesh-source seam: this call's fixture body must have installed a source"
    );
    assert!(
        !mesh_source_installed(),
        "teardown-guard seam: __SlicerTestGuard's Drop must clear the mesh source during unwinding"
    );
}
