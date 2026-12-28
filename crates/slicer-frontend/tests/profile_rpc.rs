//! RPC contract tests for frontend-neutral profile operations.

use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use serde_json::{json, Value};
use slicer_config::{assemble_registry, HostChannels};
use slicer_frontend::{ConfigSchemaDoc, FrontendResponse, FrontendSession};

fn session() -> FrontendSession {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("live registry assembles")
        .registry;
    FrontendSession::new(ConfigSchemaDoc::default()).with_registry(registry)
}

fn call(session: &mut FrontendSession, request: Value) -> FrontendResponse {
    session.handle_json(
        &serde_json::to_vec(&request).expect("request serializes"),
        &mut |_| {},
        &Arc::new(AtomicBool::new(false)),
    )
}

fn result(response: FrontendResponse) -> Value {
    assert!(response.ok, "RPC failed: {:?}", response.error);
    response.result.expect("successful response has a result")
}

#[cfg(feature = "starter-profiles")]
#[test]
fn list_profiles_exposes_the_embedded_starter_corpus() {
    let mut session = session();
    let listed = result(call(
        &mut session,
        json!({"rpc_version": "1.0.0", "op": "list-profiles"}),
    ));
    let profiles = listed.as_array().expect("profile array");
    assert_eq!(profiles.len(), 16);
    assert!(profiles
        .iter()
        .any(|profile| profile["id"] == "generic-fff-04"));
    assert!(profiles
        .iter()
        .any(|profile| profile["id"] == "generic-pla"));
    assert!(profiles
        .iter()
        .any(|profile| profile["id"] == "generic-process-020"));

    let mut empty = session
        .try_with_profiles(Vec::new())
        .expect("empty profile set is valid");
    let listed = result(call(&mut empty, json!({"op": "list-profiles"})));
    assert_eq!(listed, json!([]));
}

#[cfg(not(feature = "starter-profiles"))]
#[test]
fn list_profiles_is_empty_without_the_starter_feature() {
    let mut session = session();
    let listed = result(call(&mut session, json!({"op": "list-profiles"})));
    assert_eq!(listed, json!([]));
}

#[test]
fn resolve_profile_rpc_flattens_inheritance_and_applies_request_overrides() {
    let mut session = session();
    let response = call(
        &mut session,
        json!({
            "op": "resolve-profile",
            "profile_id": "child",
            "profiles": [
                {
                    "schema_version": "1.0.0",
                    "id": "child",
                    "name": "Child",
                    "kind": "process",
                    "inherits": "base",
                    "settings": {
                        "line_width": 0.6,
                        "future_resolve_setting": {"kept": true}
                    }
                },
                {
                    "schema_version": "1.0.0",
                    "id": "base",
                    "name": "Base",
                    "kind": "process",
                    "settings": {"line_width": 0.5, "layer_height": 0.2}
                }
            ],
            "overrides": {"request": {"line_width": 0.9}}
        }),
    );
    let resolved = result(response);
    assert_eq!(resolved["profile"]["inherits"], Value::Null);
    assert_eq!(resolved["profile"]["settings"]["layer_height"], 0.2);
    assert_eq!(resolved["profile"]["settings"]["line_width"], 0.6);
    assert_eq!(
        resolved["profile"]["unknown_settings"]["future_resolve_setting"],
        json!({"kept": true})
    );
    assert_eq!(
        resolved["unknown_settings"]["future_resolve_setting"],
        json!({"kept": true})
    );
    assert_eq!(resolved["resolved"]["line_width"], 0.9);
    assert_eq!(resolved["resolved"]["layer_height"], 0.2);
    assert!(resolved["applied_layers"]
        .as_array()
        .expect("layer labels")
        .iter()
        .any(|layer| layer == "process:child"));
}

#[test]
fn diff_profiles_rpc_reports_changes_between_resolved_documents() {
    let mut session = session();
    let diff = result(call(
        &mut session,
        json!({
            "op": "diff-profiles",
            "profile": {
                "schema_version": "1.0.0",
                "id": "current",
                "name": "Current",
                "kind": "process",
                "settings": {"line_width": 0.6, "added": true}
            },
            "base": {
                "schema_version": "1.0.0",
                "id": "base",
                "name": "Base",
                "kind": "process",
                "settings": {"line_width": 0.4, "removed": true}
            }
        }),
    ));
    assert_eq!(diff["changed"]["line_width"]["base"], 0.4);
    assert_eq!(diff["changed"]["line_width"]["current"], 0.6);
    assert_eq!(diff["added"]["added"], true);
    assert_eq!(diff["removed"]["removed"], true);
}

#[test]
fn import_orca_profile_rpc_resolves_chain_and_preserves_unknown_settings() {
    let mut session = session();
    let imported = result(call(
        &mut session,
        json!({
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
                "enable_support": ["true"],
                "future_orca_setting": {"nested": [1, 2]}
            }
        }),
    ));
    assert_eq!(imported["profiles"].as_array().map(Vec::len), Some(2));
    assert_eq!(imported["profile"]["id"], "CHILD");
    assert_eq!(imported["profile"]["settings"]["filament_density"], 1.24);
    assert_eq!(imported["profile"]["settings"]["enable_support"], true);
    assert_eq!(
        imported["profile"]["unknown_settings"]["future_orca_setting"],
        json!({"nested": [1, 2]})
    );
    assert!(imported["profile"]["settings"]
        .as_object()
        .is_some_and(|settings| !settings.contains_key("future_orca_setting")));
    assert!(imported["warnings"]
        .as_array()
        .expect("warning array")
        .iter()
        .any(|warning| warning["code"] == "unknown_setting"));

    let strict = call(
        &mut session,
        json!({
            "op": "import-orca-profile",
            "strict": true,
            "profile": {
                "type": "process",
                "name": "Strict",
                "future_orca_setting": 1
            }
        }),
    );
    assert!(!strict.ok);
    assert_eq!(
        strict.error.map(|error| error.code),
        Some("profile_unknown_settings".to_owned())
    );
}

#[test]
fn import_orca_profile_rpc_accepts_base64_bytes() {
    use base64::Engine as _;

    let mut session = session();
    let bytes = serde_json::to_vec(&json!({
        "type": "process",
        "name": "Bytes",
        "layer_height": ["0.16"]
    }))
    .expect("Orca JSON");
    let imported = result(call(
        &mut session,
        json!({
            "op": "import-orca-profile",
            "bytes": base64::engine::general_purpose::STANDARD.encode(bytes)
        }),
    ));
    assert_eq!(imported["profile"]["name"], "Bytes");
    assert_eq!(imported["profile"]["settings"]["layer_height"], 0.16);
}
