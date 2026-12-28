//! Native smoke tests for the in-memory integrated `pnp-wasm` engine.
//!
//! They drive the same `slicer-frontend` JSON wire contract and integrated
//! runtime path the browser bundle uses, with no filesystem or wasmtime host.

#![allow(missing_docs)]

use std::io::{Cursor, Write as _};

use pnp_wasm::PnpEngine;
use serde_json::{json, Value};
use slicer_frontend::{
    DiagnosticsRequest, FrontendEvent, FrontendEventPayload, FrontendOperation, FrontendRequest,
    FrontendResponse, ModelPayload, SliceRequest,
};

fn cube_stl_bytes(size_mm: f32, height_mm: f32) -> Vec<u8> {
    let v = [
        [0.0_f32, 0.0, 0.0],
        [size_mm, 0.0, 0.0],
        [size_mm, size_mm, 0.0],
        [0.0, size_mm, 0.0],
        [0.0, 0.0, height_mm],
        [size_mm, 0.0, height_mm],
        [size_mm, size_mm, height_mm],
        [0.0, size_mm, height_mm],
    ];
    let triangles = [
        [0_usize, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [2, 3, 7],
        [2, 7, 6],
        [0, 4, 7],
        [0, 7, 3],
        [1, 2, 6],
        [1, 6, 5],
    ];
    let mut out = vec![0_u8; 80];
    out.extend_from_slice(&(triangles.len() as u32).to_le_bytes());
    for [a, b, c] in triangles {
        let (pa, pb, pc) = (v[a], v[b], v[c]);
        let u = [pb[0] - pa[0], pb[1] - pa[1], pb[2] - pa[2]];
        let w = [pc[0] - pa[0], pc[1] - pa[1], pc[2] - pa[2]];
        let normal = [
            u[1] * w[2] - u[2] * w[1],
            u[2] * w[0] - u[0] * w[2],
            u[0] * w[1] - u[1] * w[0],
        ];
        for value in normal.into_iter().chain(pa).chain(pb).chain(pc) {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&0_u16.to_le_bytes());
    }
    out
}

fn cube_3mf_bytes() -> Vec<u8> {
    let vertices = [
        (80.0, 80.0, 0.0),
        (100.0, 80.0, 0.0),
        (100.0, 100.0, 0.0),
        (80.0, 100.0, 0.0),
        (80.0, 80.0, 2.0),
        (100.0, 80.0, 2.0),
        (100.0, 100.0, 2.0),
        (80.0, 100.0, 2.0),
    ];
    let triangles = [
        (0, 2, 1),
        (0, 3, 2),
        (4, 5, 6),
        (4, 6, 7),
        (0, 1, 5),
        (0, 5, 4),
        (2, 3, 7),
        (2, 7, 6),
        (0, 4, 7),
        (0, 7, 3),
        (1, 2, 6),
        (1, 6, 5),
    ];
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<model unit=\"millimeter\" xmlns=\"http://schemas.microsoft.com/3dmanufacturing/core/2015/02\">\n  <resources>\n    <object id=\"1\" type=\"model\">\n      <mesh>\n        <vertices>\n",
    );
    for (x, y, z) in vertices {
        xml.push_str(&format!(
            "          <vertex x=\"{x}\" y=\"{y}\" z=\"{z}\" />\n"
        ));
    }
    xml.push_str("        </vertices>\n        <triangles>\n");
    for (v1, v2, v3) in triangles {
        xml.push_str(&format!(
            "          <triangle v1=\"{v1}\" v2=\"{v2}\" v3=\"{v3}\" />\n"
        ));
    }
    xml.push_str(
        "        </triangles>\n      </mesh>\n    </object>\n  </resources>\n  <build>\n    <item objectid=\"1\" />\n  </build>\n</model>\n",
    );

    let mut zip_bytes = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(Cursor::new(&mut zip_bytes));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        writer
            .start_file("3D/3dmodel.model", options)
            .expect("start 3dmodel.model");
        writer
            .write_all(xml.as_bytes())
            .expect("write 3dmodel.model");
        writer.finish().expect("finish 3mf archive");
    }
    zip_bytes
}

fn slice_envelope(model: ModelPayload, config: Value) -> Vec<u8> {
    let request = SliceRequest {
        model,
        config,
        progress: true,
        ..Default::default()
    };
    let envelope = FrontendRequest::new(FrontendOperation::Slice(request)).with_id("smoke-slice");
    serde_json::to_vec(&envelope).expect("slice envelope serializes")
}

fn run_slice(engine: &mut PnpEngine, request: &[u8]) -> (FrontendResponse, Vec<FrontendEvent>) {
    let mut events = Vec::new();
    let response = engine.handle_json(request, &mut |event| events.push(event));
    (response, events)
}

fn result_of(response: &FrontendResponse) -> &Value {
    response
        .result
        .as_ref()
        .unwrap_or_else(|| panic!("expected ok response, got {response:?}"))
}

fn assert_integrated_slice_outcome(response: &FrontendResponse, events: &[FrontendEvent]) {
    assert!(response.ok, "slice must succeed: {response:?}");
    let result = result_of(response);
    let gcode = result["gcode"].as_str().expect("gcode is a string");
    assert!(
        gcode.lines().count() > 20,
        "gcode must contain a real toolpath program, got {} lines",
        gcode.lines().count()
    );
    assert!(gcode.contains("G1"), "gcode must contain extrusion moves");
    let layer_count = result["layer_count"].as_u64().expect("layer_count");
    assert!(
        layer_count >= 5,
        "a 2 mm cube at 0.2 mm layers must emit multiple layers, got {layer_count}"
    );
    assert_eq!(result["preview_ir"]["preview_ir_version"], "1.0.0");
    let preview_layers = result["preview_ir"]["layers"]
        .as_array()
        .expect("preview_ir.layers array");
    assert!(
        !preview_layers.is_empty(),
        "capture_preview must populate structured layers"
    );

    assert!(
        matches!(
            events.first().map(|event| &event.payload),
            Some(FrontendEventPayload::Started { .. })
        ),
        "first event must be started"
    );
    assert!(
        matches!(
            events.last().map(|event| &event.payload),
            Some(FrontendEventPayload::Completed { .. })
        ),
        "last event must be completed"
    );
    let layer_progress = events
        .iter()
        .filter(|event| {
            matches!(
                &event.payload,
                FrontendEventPayload::Progress { layer: Some(_), .. }
            )
        })
        .count();
    assert!(
        layer_progress >= 4,
        "runtime progress must stream per-layer events, got {layer_progress}"
    );
    let sequences: Vec<u64> = events.iter().map(|event| event.sequence).collect();
    let expected: Vec<u64> = (1..=events.len() as u64).collect();
    assert_eq!(sequences, expected, "event sequences must be contiguous");
    assert!(
        events
            .iter()
            .all(|event| event.rpc_version == slicer_frontend::FRONTEND_RPC_VERSION),
        "every event must carry the current wire version"
    );
}

#[test]
fn in_memory_stl_slices_end_to_end_with_streaming_progress() {
    let mut engine = PnpEngine::new().expect("engine builds from embedded manifests");
    let request = slice_envelope(
        ModelPayload {
            bytes: cube_stl_bytes(20.0, 2.0),
            label: Some("cube.stl".to_owned()),
            format: Some("stl".to_owned()),
        },
        json!({
            "layer_height": 0.2,
            "initial_layer_print_height": 0.2,
        }),
    );
    let (response, events) = run_slice(&mut engine, &request);
    assert_integrated_slice_outcome(&response, &events);
    assert_eq!(response.id.as_deref(), Some("smoke-slice"));
}

#[test]
fn in_memory_3mf_slices_end_to_end_without_filesystem() {
    let mut engine = PnpEngine::new().expect("engine builds from embedded manifests");
    let request = slice_envelope(
        ModelPayload {
            bytes: cube_3mf_bytes(),
            label: Some("cube.3mf".to_owned()),
            format: Some("3mf".to_owned()),
        },
        json!({
            "layer_height": 0.2,
            "initial_layer_print_height": 0.2,
        }),
    );
    let (response, events) = run_slice(&mut engine, &request);
    assert_integrated_slice_outcome(&response, &events);
}

#[test]
fn cancel_token_cancels_before_and_during_slice() {
    let mut engine = PnpEngine::new().expect("engine builds from embedded manifests");
    let token = engine.cancel_token();
    let request = slice_envelope(
        ModelPayload {
            bytes: cube_stl_bytes(20.0, 2.0),
            label: Some("cube.stl".to_owned()),
            format: Some("stl".to_owned()),
        },
        json!({
            "layer_height": 0.2,
            "initial_layer_print_height": 0.2,
        }),
    );

    token.cancel();
    assert!(token.is_cancelled());
    let (cancelled_before, events_before) = run_slice(&mut engine, &request);
    assert!(!cancelled_before.ok, "pre-cancelled slice must fail");
    assert_eq!(
        cancelled_before
            .error
            .as_ref()
            .map(|error| error.code.as_str()),
        Some("cancelled")
    );
    assert!(
        matches!(
            events_before.last().map(|event| &event.payload),
            Some(FrontendEventPayload::Cancelled { .. })
        ),
        "cancelled response must end with a cancelled event"
    );

    // A cancel requested from the progress callback aborts the slice.
    token.reset();
    assert!(!token.is_cancelled());
    let mut events_after = Vec::new();
    let response = engine.handle_json(&request, &mut |event| {
        if matches!(
            event.payload,
            FrontendEventPayload::Progress { layer: Some(_), .. }
        ) {
            token.cancel();
        }
        events_after.push(event);
    });
    assert!(
        !response.ok,
        "cancellation from callback must fail the slice"
    );
    assert_eq!(
        response.error.as_ref().map(|error| error.code.as_str()),
        Some("cancelled")
    );
    assert!(
        matches!(
            events_after.last().map(|event| &event.payload),
            Some(FrontendEventPayload::Cancelled { .. })
        ),
        "callback-cancelled run must finish with cancelled event"
    );

    // Resetting the token makes the same engine usable again.
    token.reset();
    let (recovered, recovered_events) = run_slice(&mut engine, &request);
    assert_integrated_slice_outcome(&recovered, &recovered_events);
}

#[test]
fn integrated_catalog_schema_and_diagnostics_are_exposed() {
    let mut engine = PnpEngine::new().expect("engine builds from embedded manifests");
    let mut noop = |_event: FrontendEvent| {};

    let capabilities = engine.handle_json(
        &serde_json::to_vec(&FrontendRequest::new(FrontendOperation::Capabilities))
            .expect("capabilities serializes"),
        &mut noop,
    );
    assert!(capabilities.ok, "capabilities: {capabilities:?}");
    let capabilities = result_of(&capabilities);
    assert_eq!(capabilities["rpc_version"], "1.0.0");
    assert_eq!(capabilities["config_schema_version"], "1.6.0");
    assert_eq!(capabilities["capabilities"]["scad"], cfg!(feature = "scad"));

    let catalog = engine.handle_json(
        &serde_json::to_vec(&FrontendRequest::new(FrontendOperation::Catalog))
            .expect("catalog serializes"),
        &mut noop,
    );
    assert!(catalog.ok, "catalog: {catalog:?}");
    let modules = result_of(&catalog)
        .as_array()
        .expect("catalog is an array")
        .len();
    assert!(
        modules >= 30,
        "integrated catalog must expose the full core-module tier, got {modules}"
    );

    let schema = engine.handle_json(
        &serde_json::to_vec(&FrontendRequest::new(FrontendOperation::ConfigSchema))
            .expect("schema serializes"),
        &mut noop,
    );
    assert!(schema.ok, "schema: {schema:?}");
    let schema = result_of(&schema);
    assert_eq!(schema["schema_version"], "1.6.0");
    assert!(
        schema["modules"]
            .as_array()
            .is_some_and(|entries| entries.len() >= 30),
        "schema must list the integrated modules"
    );

    let diagnostics = engine.handle_json(
        &serde_json::to_vec(&FrontendRequest::new(FrontendOperation::Diagnostics(
            DiagnosticsRequest::default(),
        )))
        .expect("diagnostics serializes"),
        &mut noop,
    );
    assert!(diagnostics.ok, "diagnostics: {diagnostics:?}");
    let diagnostics = result_of(&diagnostics);
    assert_eq!(diagnostics["pass"], true);
    assert!(
        diagnostics["modules_loaded"]
            .as_u64()
            .is_some_and(|loaded| loaded >= 30),
        "diagnostics must report the loaded integrated modules"
    );
}

#[test]
fn filesystem_only_inputs_are_rejected_by_the_in_memory_transport() {
    let mut engine = PnpEngine::new().expect("engine builds from embedded manifests");
    let mut noop = |_event: FrontendEvent| {};

    let path_request = SliceRequest {
        model_path: Some("/tmp/model.stl".to_owned()),
        ..Default::default()
    };
    let response = engine.handle_json(
        &serde_json::to_vec(&FrontendRequest::new(FrontendOperation::Slice(
            path_request,
        )))
        .expect("request serializes"),
        &mut noop,
    );
    assert!(!response.ok);
    assert_eq!(
        response.error.as_ref().map(|error| error.code.as_str()),
        Some("unsupported_operation")
    );

    let dirs_request = SliceRequest {
        model: ModelPayload {
            bytes: cube_stl_bytes(20.0, 2.0),
            label: Some("cube.stl".to_owned()),
            format: Some("stl".to_owned()),
        },
        module_dirs: vec!["modules/external".to_owned()],
        progress: false,
        ..Default::default()
    };
    let response = engine.handle_json(
        &serde_json::to_vec(&FrontendRequest::new(FrontendOperation::Slice(
            dirs_request,
        )))
        .expect("request serializes"),
        &mut noop,
    );
    assert!(!response.ok);
    assert_eq!(
        response.error.as_ref().map(|error| error.code.as_str()),
        Some("unsupported_operation")
    );
}
