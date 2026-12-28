//! End-to-end Ticket 06 RPC slice + Preview IR contract.

use std::path::Path;

use assert_cmd::Command;
use slicer_frontend::{FrontendOperation, FrontendRequest, ModelPayload, SliceRequest};

#[test]
fn neutral_rpc_slice_returns_clean_gcode_and_structured_preview() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let model_path = root.join("resources/regression_wedge.stl");
    let bytes = std::fs::read(&model_path).expect("regression wedge fixture reads");
    let request = FrontendRequest::new(FrontendOperation::Slice(SliceRequest {
        model: ModelPayload {
            bytes,
            label: Some("regression_wedge.stl".to_string()),
            format: Some("stl".to_string()),
        },
        progress: false,
        ..Default::default()
    }))
    .with_id("ticket-06-neutral");

    let output = Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .args(["frontend-rpc", "--no-default-module-paths"])
        .write_stdin(serde_json::to_string(&request).expect("request serializes"))
        .output()
        .expect("frontend-rpc runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "neutral RPC slice must exit 0; stderr:\n{stderr}\nstdout:\n{stdout}"
    );
    let response: serde_json::Value = serde_json::from_str(&stdout)
        .unwrap_or_else(|error| panic!("response is JSON ({error}): {stdout}"));
    assert_eq!(
        response["ok"], true,
        "RPC error: {response}; stderr: {stderr}"
    );
    let result = &response["result"];
    let gcode = result["gcode"].as_str().expect("G-code string");
    assert!(!gcode.contains("OrcaSlicer-compatible"));
    assert!(!gcode.contains("Generic PNP Printer"));
    // `spiral_mode` is a live PnP registry key now (packet 25), emitted from
    // the resolved config even under the Neutral profile; `raft_layers`
    // remains Orca-only padding and must stay absent.
    assert!(gcode.contains("; spiral_mode = 0"));
    assert!(!gcode.contains("; raft_layers ="));

    assert_eq!(result["preview_ir"]["preview_ir_version"], "1.0.0");
    let layers = result["preview_ir"]["layers"]
        .as_array()
        .expect("preview layers array");
    assert!(!layers.is_empty(), "real slice must produce preview layers");
    let chunk = layers
        .iter()
        .flat_map(|layer| layer["toolpaths"].as_array().into_iter().flatten())
        .find(|chunk| {
            chunk["coordinates"]
                .as_array()
                .is_some_and(|coordinates| coordinates.len() >= 6)
        })
        .expect("at least one structured toolpath with two points");
    let coordinates = chunk["coordinates"].as_array().expect("coordinates");
    let widths = chunk["widths_mm"].as_array().expect("width metadata");
    assert_eq!(coordinates.len() % 3, 0);
    assert_eq!(widths.len(), coordinates.len() / 3);
    assert!(chunk["role"].as_str().is_some());
    assert!(chunk["tool_index"].as_u64().is_some());
    assert!(chunk["speed_factor"].as_f64().is_some());
}
