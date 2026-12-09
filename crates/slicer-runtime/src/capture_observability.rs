//! Process-wide observability for the typed-tap capture API.
//!
//! `ordinary_slice_has_no_tap_capture` proves from the filesystem that an
//! ordinary slice writes no bundle, manifest or PNG. That cannot observe an
//! in-process call into the capture executors whose output is discarded, so the
//! capture-off guarantee had no in-process observable. This module supplies
//! one: a relaxed counter incremented at every capture-executor entry point,
//! including requests rejected by validation. An ordinary `run_slice` must
//! leave it unchanged.
//!
//! The ordinary path never touches the counter, and a capture request pays one
//! relaxed atomic add — negligible beside a WASM dispatch. The counter is
//! process-wide because the guarantee is about the process: a caller that
//! slices and then reads the counter sees every capture this process started.

use std::sync::atomic::{AtomicU64, Ordering};

static CAPTURE_INVOCATIONS: AtomicU64 = AtomicU64::new(0);

/// Record one entry into a typed-tap capture executor.
///
/// Called by [`crate::layer_executor::execute_captured_stages_with_support_tools`]
/// and [`crate::layer_executor::execute_blackboard_taps`] before any validation,
/// so a rejected request still counts as an invocation.
pub(crate) fn record_capture_invocation() {
    CAPTURE_INVOCATIONS.fetch_add(1, Ordering::Relaxed);
}

/// Number of typed-tap capture executions started in this process.
///
/// Counts every entry into the capture executors, including requests that were
/// rejected or produced no capture. An ordinary [`crate::run::run_slice`] must
/// leave this value unchanged from before the call; a visual-debug capture
/// increases it. Read it before and after the operation under test, since it is
/// process-wide.
pub fn capture_invocations() -> u64 {
    CAPTURE_INVOCATIONS.load(Ordering::Relaxed)
}
