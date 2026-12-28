//! Transport-adapter contract tests for `pnp_cli module config-schema`
//! (`1.6.0`) and `pnp_cli frontend-rpc` (`slicer-frontend` RPC `1.0.0`).

use assert_cmd::Command;
use serde_json::Value;

fn pnp_cli() -> Command {
    Command::cargo_bin("pnp_cli").expect("pnp_cli binary")
}

fn parse_stdout_json(output: &std::process::Output, context: &str) -> Value {
    let stdout = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&stdout).unwrap_or_else(|error| {
        panic!(
            "{context}: stdout must be one JSON document ({error})\nstdout:\n{stdout}\nstderr:\n{}",
            String::from_utf8_lossy(&output.stderr)
        )
    })
}

fn config_schema() -> Value {
    let output = pnp_cli()
        .args(["module", "config-schema", "--no-default-module-paths"])
        .output()
        .expect("run module config-schema");
    assert!(
        output.status.success(),
        "config-schema must exit 0; stderr:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    parse_stdout_json(&output, "module config-schema")
}

fn rpc(request: &Value) -> (bool, Value) {
    let output = pnp_cli()
        .args(["frontend-rpc", "--no-default-module-paths"])
        .write_stdin(request.to_string())
        .output()
        .expect("run frontend-rpc");
    let json = parse_stdout_json(&output, "frontend-rpc");
    (output.status.success(), json)
}

#[test]
fn config_schema_reports_1_6_0_with_backward_compatible_halves_and_full_catalog() {
    let doc = config_schema();
    assert_eq!(doc["schema_version"].as_str(), Some("1.6.0"));
    assert!(doc["capabilities"]["scad"].is_boolean());

    // Backward-compatible 1.x halves stay present with their documented shape.
    let schema = doc["schema"].as_array().expect("schema[] array");
    let classic = schema
        .iter()
        .find(|entry| entry["module"] == "com.core.classic-perimeters")
        .expect("classic-perimeters schema entry");
    let slice_has_paint = classic["fields"]
        .as_array()
        .expect("fields array")
        .iter()
        .find(|field| field["key"] == "slice_has_paint")
        .expect("slice_has_paint field");
    assert_eq!(
        slice_has_paint["internal"], true,
        "slice_has_paint must be marked internal on the wire"
    );
    for key in [
        "scope",
        "internal",
        "required",
        "overridable_per_object",
        "overridable_per_region",
        "overridable_per_layer",
        "value_labels",
        "ui_placement",
        "visible_if",
    ] {
        assert!(
            slice_has_paint.get(key).is_some(),
            "schema field must carry metadata key '{key}'"
        );
    }
    let overlap = classic["fields"]
        .as_array()
        .unwrap()
        .iter()
        .find(|field| field["key"] == "infill_wall_overlap")
        .expect("infill_wall_overlap field");
    assert_eq!(overlap["values"], Value::Null);

    let host = doc["host"].as_array().expect("host[] array");
    assert!(
        host.iter().any(|entry| entry["key"] == "support_type"),
        "host[] must declare support_type"
    );
    for key in ["pnp_disabled_modules", "pnp_claim_holders"] {
        assert!(
            host.iter().any(|entry| entry["key"] == key),
            "host[] must declare reserved lifecycle key {key}"
        );
    }
    assert_eq!(
        host.iter()
            .filter(|entry| entry["key"] == "support_type")
            .count(),
        1,
        "support_type must appear exactly once (no duplicated HOST_RUNTIME_KEYS row)"
    );
    for entry in host {
        for key in ["key", "type", "default", "scope", "values"] {
            assert!(
                entry.get(key).is_some(),
                "host entry must keep legacy key '{key}'"
            );
        }
    }

    // Full module catalog, including modules with no schema fields.
    let modules = doc["modules"].as_array().expect("modules[] array");
    assert_eq!(
        modules.len(),
        46,
        "all 46 integrated core modules must be reported in modules[]"
    );
    let classic_catalog = modules
        .iter()
        .find(|entry| entry["id"] == "com.core.classic-perimeters")
        .expect("classic-perimeters catalog entry");
    assert_eq!(classic_catalog["version"], "0.1.0");
    assert_eq!(classic_catalog["stage"], "Layer::Perimeters");
    assert_eq!(classic_catalog["provenance"], "integrated");
    assert_eq!(classic_catalog["display_name"], "Classic Perimeters");
    assert_eq!(
        classic_catalog["description"],
        "Core classic perimeters module"
    );
    assert_eq!(classic_catalog["author"], "modular-slicer");
    assert_eq!(classic_catalog["license"], "MIT");
    assert!(classic_catalog["claims"].as_array().is_some());
    assert!(classic_catalog["requires_claims"].as_array().is_some());
    assert!(classic_catalog["pages"].as_array().is_some());
    assert!(classic_catalog["region_splits"].as_array().is_some());
    assert!(classic_catalog["paint_only"].is_boolean());
    assert_eq!(classic_catalog["enabled"], true);
    assert_eq!(classic_catalog["enabled_by_default"], true);
    assert!(classic_catalog["toggleable"].is_boolean());
    let claims = doc["claims"].as_array().expect("claims[] array");
    assert!(
        !claims.is_empty(),
        "integrated modules must advertise claims"
    );
    let sparse = claims
        .iter()
        .find(|entry| entry["claim_id"] == "claim:sparse-fill")
        .expect("sparse-fill claim catalog entry");
    for key in [
        "display_name",
        "candidates",
        "default_holder",
        "region_overridable",
        "selectable",
    ] {
        assert!(sparse.get(key).is_some(), "claim entry must carry {key}");
    }
    let catalog_ids: std::collections::BTreeSet<&str> = modules
        .iter()
        .map(|entry| entry["id"].as_str().expect("module id"))
        .collect();
    for expected in [
        "com.core.classic-perimeters",
        "com.core.arachne-perimeters",
        "com.core.tree-support-planner",
        "com.core.traditional-support-planner",
        "com.core.wave-overhangs",
        "com.core.raft-default",
    ] {
        assert!(
            catalog_ids.contains(expected),
            "modules[] must include {expected}"
        );
    }
}

#[test]
fn frontend_rpc_envelope_1_0_0_matches_config_schema_and_handles_operations() {
    let doc = config_schema();

    let (ok, capabilities) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "cap-1",
        "op": "capabilities"
    }));
    assert!(ok, "capabilities must succeed: {capabilities}");
    assert_eq!(capabilities["rpc_version"], "1.0.0");
    assert_eq!(capabilities["id"], "cap-1");
    assert_eq!(capabilities["ok"], true);
    assert_eq!(capabilities["result"]["config_schema_version"], "1.6.0");
    assert_eq!(capabilities["result"]["capabilities"], doc["capabilities"]);

    let (ok, catalog) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "cat-1",
        "op": "catalog"
    }));
    assert!(ok, "catalog must succeed: {catalog}");
    assert_eq!(catalog["rpc_version"], "1.0.0");
    assert_eq!(catalog["result"], doc["modules"]);

    let (ok, schema) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "schema-1",
        "op": "config-schema"
    }));
    assert!(ok, "config-schema RPC must succeed: {schema}");
    assert_eq!(schema["result"], doc);

    let (ok, bad_version) = rpc(&serde_json::json!({
        "rpc_version": "2.0.0",
        "id": "bad-1",
        "op": "catalog"
    }));
    assert!(!ok, "unsupported RPC major must fail");
    assert_eq!(bad_version["ok"], false);
    assert_eq!(bad_version["error"]["code"], "unsupported_rpc_version");
}

#[test]
fn frontend_rpc_validates_and_resolves_config_through_core_registry() {
    let (ok, resolved) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "resolve-1",
        "op": "resolve-config",
        "config": { "line_width": 0.45, "enable_support": true }
    }));
    assert!(ok, "resolve-config must succeed: {resolved}");
    assert_eq!(resolved["result"]["resolved"]["line_width"], 0.45);
    assert_eq!(resolved["result"]["resolved"]["enable_support"], true);
    assert!(
        resolved["result"]["resolved_key_count"]
            .as_u64()
            .unwrap_or(0)
            > 10
    );

    let (ok, valid) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "validate-1",
        "op": "validate-config",
        "config": { "line_width": 0.4 },
        "strict": true
    }));
    assert!(ok, "validate-config must succeed: {valid}");
    assert_eq!(valid["result"]["valid"], true);
    assert_eq!(valid["result"]["errors"], serde_json::json!([]));

    let (ok, invalid) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "validate-2",
        "op": "validate-config",
        "config": { "line_width": "not-a-number" },
        "strict": true
    }));
    assert!(ok, "validate-config returns ok with valid=false: {invalid}");
    assert_eq!(invalid["result"]["valid"], false);
    assert!(!invalid["result"]["errors"]
        .as_array()
        .expect("errors array")
        .is_empty());

    let (ok, unknown_lenient) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "validate-3",
        "op": "validate-config",
        "config": { "not_a_declared_key": 1 },
        "strict": false
    }));
    assert!(
        ok,
        "validate-config lenient must succeed: {unknown_lenient}"
    );
    assert_eq!(unknown_lenient["result"]["valid"], true);
    assert_eq!(
        unknown_lenient["result"]["warnings"][0]["code"],
        "unrecognized_key"
    );

    let (ok, unknown_strict) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "validate-4",
        "op": "validate-config",
        "config": { "not_a_declared_key": 1 },
        "strict": true
    }));
    assert!(ok, "validate-config strict must succeed: {unknown_strict}");
    assert_eq!(unknown_strict["result"]["valid"], false);
    assert_eq!(
        unknown_strict["result"]["errors"][0]["code"],
        "unrecognized_key"
    );
}

#[test]
fn frontend_rpc_disabled_module_field_returns_structured_lifecycle_error() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root");
    let model = root.join("resources/regression_wedge.stl");
    let (ok, response) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "slice-disabled-1",
        "op": "slice",
        "model_path": model.to_string_lossy(),
        "disabled_modules": ["com.core.rectilinear-infill"],
        "progress": false
    }));

    assert!(!ok, "disabling an active holder must fail: {response}");
    assert_eq!(response["ok"], false);
    assert_eq!(response["error"]["code"], "module_lifecycle_validation");
    let details = response["error"]["details"].to_string();
    assert!(details.contains("DisabledClaimHolder"), "{details}");
    assert!(details.contains("com.core.rectilinear-infill"), "{details}");
    assert!(details.contains("claim:sparse-fill"), "{details}");
}

#[test]
fn frontend_rpc_profile_endpoints_list_resolve_diff_and_import() {
    let (ok, listed) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "profiles-1",
        "op": "list-profiles"
    }));
    assert!(ok, "list-profiles must exit 0: {listed}");
    assert_eq!(listed["ok"], true);
    assert_eq!(listed["result"].as_array().map(Vec::len), Some(16));

    let (ok, resolved) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "profiles-2",
        "op": "resolve-profile",
        "profile_id": "generic-process-020",
        "overrides": {"request": {"line_width": 0.55}}
    }));
    assert!(ok, "resolve-profile must exit 0: {resolved}");
    assert_eq!(resolved["ok"], true, "{resolved}");
    assert_eq!(resolved["result"]["profile"]["id"], "generic-process-020");
    assert_eq!(
        resolved["result"]["profile"]["settings"]["layer_height"],
        0.2
    );
    assert_eq!(resolved["result"]["resolved"]["line_width"], 0.55);

    let (ok, diff) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "profiles-3",
        "op": "diff-profiles",
        "profile": {
            "schema_version": "1.0.0",
            "id": "current",
            "name": "Current",
            "kind": "process",
            "settings": {"line_width": 0.6}
        },
        "base": {
            "schema_version": "1.0.0",
            "id": "base",
            "name": "Base",
            "kind": "process",
            "settings": {"line_width": 0.4}
        }
    }));
    assert!(ok, "diff-profiles must exit 0: {diff}");
    assert_eq!(diff["result"]["changed"]["line_width"]["base"], 0.4);
    assert_eq!(diff["result"]["changed"]["line_width"]["current"], 0.6);

    let (ok, imported) = rpc(&serde_json::json!({
        "rpc_version": "1.0.0",
        "id": "profiles-4",
        "op": "import-orca-profile",
        "chain": [{
            "type": "filament",
            "name": "Base",
            "setting_id": "BASE",
            "filament_density": ["1.2"]
        }],
        "profile": {
            "type": "filament",
            "name": "Child",
            "setting_id": "CHILD",
            "inherits": "Base",
            "filament_density": ["1.24"],
            "future_orca_setting": {"preserved": true}
        }
    }));
    assert!(ok, "import-orca-profile must exit 0: {imported}");
    assert_eq!(imported["ok"], true, "{imported}");
    assert_eq!(
        imported["result"]["profile"]["settings"]["filament_density"],
        1.24
    );
    assert_eq!(
        imported["result"]["profile"]["unknown_settings"]["future_orca_setting"],
        serde_json::json!({"preserved": true})
    );
    assert!(imported["result"]["warnings"]
        .as_array()
        .expect("warnings array")
        .iter()
        .any(|warning| warning["code"] == "unknown_setting"));
}
