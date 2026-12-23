//! Contract tests for `WasmRuntimeDispatcher`'s auto-trait soundness
//! (packet `rust-audit-remediation_02_live-bugs-and-soundness`, BUG-01).
//!
//! `runtime_dispatcher_is_send_and_sync_without_an_unsafe_impl` is a
//! compile-time assertion: the test binary fails to build unless
//! `WasmRuntimeDispatcher` is `Send + Sync` on the compiler's own terms,
//! with no `unsafe impl Sync` anywhere in `crates/slicer-wasm-host/src/`
//! (that absence is gated separately by `rg -c 'unsafe impl Sync'`).
//!
//! `concurrent_postpass_dispatch_records_every_call` then exercises the
//! honesty of that derive: eight `run_text_postprocess` calls through one
//! shared `&WasmRuntimeDispatcher` on two threads must each leave exactly
//! one capture entry, with no panic and no deadlock.
//!
//! `capture_drains_empty_and_skip_unbatched_calls` pins the drain
//! contract: the four `take_*` methods keep their `&mut self` receivers,
//! empty the stash on first drain, and never push an empty inner vector
//! for a dispatch that made no batched host-service call.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{ConfigView, MeshIR};
use slicer_wasm_host::{
    CompiledModuleLive, PostpassStageInput, PostpassStageRunner, WasmComponent, WasmInstancePool,
    WasmRuntimeDispatcher,
};

/// The real macro-authored text-postprocess guest artifact. Test guests are
/// excluded from the workspace and cargo never rebuilds them, so the
/// artifact is the committed `.component.wasm` sibling of the guest source.
fn text_postpass_guest_component() -> Arc<WasmComponent> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("test-guests")
        .join("sdk-postpass-text-guest.component.wasm");
    assert!(
        path.exists(),
        "test guest artifact missing: {} — run `cargo xtask build-guests`",
        path.display()
    );
    crate::common::wasm_cache::compiled_component_at(&path)
}

fn text_postpass_module<'a>(
    module_id: &'a String,
    component: &Arc<WasmComponent>,
) -> CompiledModuleLive<'a> {
    CompiledModuleLive::new(
        module_id,
        WasmInstancePool::placeholder(),
        Some(Arc::clone(component)),
        &[],
        Arc::new(ConfigView::from_map(HashMap::new())),
    )
}

fn text_postpass_input() -> PostpassStageInput<'static> {
    PostpassStageInput {
        mesh: Arc::new(MeshIR::default()),
        _phantom: std::marker::PhantomData,
    }
}

#[test]
fn runtime_dispatcher_is_send_and_sync_without_an_unsafe_impl() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<WasmRuntimeDispatcher>();
}

/// AC-2: eight concurrent `run_text_postprocess` calls (two threads × four
/// calls) through one shared `&WasmRuntimeDispatcher` over the real guest
/// artifact leave exactly eight fuel entries and eight profile-marks
/// vectors — one-to-one with the eight calls — with no panic and no
/// deadlock. A plain shared reference is used (not an `Arc`) because the
/// point is that sharing `&WasmRuntimeDispatcher` across threads is sound.
#[test]
fn concurrent_postpass_dispatch_records_every_call() {
    let component = text_postpass_guest_component();
    let mut dispatcher = WasmRuntimeDispatcher::new(crate::common::wasm_cache::shared_engine());
    let module_id = String::from("concurrent-text-postpass");
    let module = text_postpass_module(&module_id, &component);

    let dispatcher_ref = &dispatcher;
    let module_ref = &module;
    let per_thread = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..2)
            .map(|thread_index| {
                scope.spawn(move || {
                    (0..4)
                        .map(|call_index| {
                            dispatcher_ref.run_text_postprocess(
                                &String::from("PostPass::TextPostProcess"),
                                module_ref,
                                text_postpass_input(),
                                format!("; thread {thread_index} call {call_index}\n"),
                            )
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().expect("dispatch thread panicked"))
            .collect::<Vec<_>>()
    });

    let results: Vec<_> = per_thread.into_iter().flatten().collect();
    assert_eq!(results.len(), 8, "two threads × four calls must all run");
    for (index, result) in results.iter().enumerate() {
        assert!(
            result.is_ok(),
            "concurrent dispatch {index} failed: {:?}",
            result.as_ref().err()
        );
    }

    let call_fuel = dispatcher.take_call_fuel();
    assert_eq!(
        call_fuel.len(),
        8,
        "exactly one fuel entry per call, one-to-one with the eight calls"
    );
    let profile_marks = dispatcher.take_profile_marks();
    assert_eq!(
        profile_marks.len(),
        8,
        "exactly one profile-marks vector per call, one-to-one with the eight calls"
    );
}

/// AC-N1: the capture drains keep their `&mut self` receivers and empty the
/// stash — a second `take_call_fuel()` returns `Vec::new()`, a second
/// `take_profile_marks()` returns `Vec::new()`, and `take_batch_calls()`
/// never contains an empty inner `Vec`: the text guest makes no batched
/// host-service call, so its dispatch pushes nothing on that channel (the
/// skip condition in `stash_postpass_batch_calls`).
#[test]
fn capture_drains_empty_and_skip_unbatched_calls() {
    let component = text_postpass_guest_component();
    let mut dispatcher = WasmRuntimeDispatcher::new(crate::common::wasm_cache::shared_engine());
    let module_id = String::from("drain-text-postpass");
    let module = text_postpass_module(&module_id, &component);

    let output = dispatcher.run_text_postprocess(
        &String::from("PostPass::TextPostProcess"),
        &module,
        text_postpass_input(),
        String::from("; drain probe\n"),
    );
    assert!(
        output.is_ok(),
        "the drain-probe dispatch must succeed: {:?}",
        output.err()
    );

    let call_fuel = dispatcher.take_call_fuel();
    assert_eq!(
        call_fuel.len(),
        1,
        "the one dispatch stashed exactly one fuel entry"
    );
    let profile_marks = dispatcher.take_profile_marks();
    assert_eq!(
        profile_marks.len(),
        1,
        "the one dispatch stashed exactly one profile-marks vector"
    );

    let batch_calls = dispatcher.take_batch_calls();
    assert!(
        batch_calls.iter().all(|inner| !inner.is_empty()),
        "take_batch_calls() must never contain an empty inner Vec, got {batch_calls:?}"
    );
    assert!(
        batch_calls.is_empty(),
        "a dispatch with no batched host-service call pushes nothing, got {batch_calls:?}"
    );

    let second_fuel: Vec<u64> = dispatcher.take_call_fuel();
    assert_eq!(
        second_fuel,
        Vec::<u64>::new(),
        "a second take_call_fuel() returns Vec::new()"
    );
    let second_marks = dispatcher.take_profile_marks();
    assert!(
        second_marks.is_empty(),
        "a second take_profile_marks() returns Vec::new()"
    );
    let second_batch_calls = dispatcher.take_batch_calls();
    assert!(
        second_batch_calls.is_empty(),
        "a second take_batch_calls() returns Vec::new()"
    );
}
