#![allow(missing_docs)]

//! Packet 36 AC-6(b): the `pressure-equalizer.wasm` component exports
//! `slicer:plugin-pages/pages@1.0.0` alongside its
//! `PostPass::GCodePostProcess` export, answers `"status"` with valid JSON, and
//! rejects an unknown page id with `Err`.

use std::path::PathBuf;

use slicer_wasm_host::plugin_pages::{call_plugin_page_data, PluginPageError};

fn wasm_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/pressure-equalizer/pressure-equalizer.wasm")
}

#[test]
fn plugin_pages_pressure_equalizer() {
    let path = wasm_path();
    assert!(
        path.is_file(),
        "the guest artifact must exist at {} (run `cargo xtask build-guests`)",
        path.display()
    );

    let payload = call_plugin_page_data("com.core.pressure-equalizer", &path, "status", "{}")
        .expect("the status page must answer");
    let parsed: serde_json::Value =
        serde_json::from_str(&payload).expect("the status page must return valid JSON");
    assert_eq!(parsed["module"], "com.core.pressure-equalizer");
    assert_eq!(
        parsed["enabled"], false,
        "a freshly instantiated component has run nothing, so the slope default 0 disables it"
    );
    assert_eq!(parsed["last_run"]["smoothed_moves"], 0);
    assert!(parsed["slope"].is_number(), "slope must be a JSON number");
    assert!(
        parsed["segment_length"].is_number(),
        "segment_length must be a JSON number"
    );
    assert!(
        parsed["external_only"].is_boolean(),
        "external_only must be a JSON boolean"
    );

    match call_plugin_page_data("com.core.pressure-equalizer", &path, "nope", "{}") {
        Err(PluginPageError::GuestError(message)) => {
            assert!(
                message.contains("unknown page") && message.contains("nope"),
                "the rejection must name the unknown page: {message}"
            );
        }
        other => panic!("an unknown page id must be rejected with Err, got {other:?}"),
    }
}
