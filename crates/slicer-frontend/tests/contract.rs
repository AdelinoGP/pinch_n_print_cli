//! Contract tests for the `slicer-frontend` canonical schema (`1.6.0`) and
//! RPC envelope (`1.0.0`).

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use serde_json::{json, Value};
use slicer_config::{assemble_registry, ConfigSchemaRegistry, HostChannels, ModuleDeclaration};
use slicer_frontend::{
    CatalogPage, CatalogRegionSplit, ClaimCatalogEntry, ConfigResolutionTarget, ConfigSchemaDoc,
    FieldMetadata, FieldSchemaEntry, FrontendBackend, FrontendError, FrontendEvent,
    FrontendEventPayload, FrontendOperation, FrontendRequest, FrontendSession, HostSchemaEntry,
    ModelPayload, ModuleCatalogEntry, ModuleSchemaEntry, ResolveConfigRequest, SchemaCapabilities,
    SliceRequest, SliceResponse, UiPlacement, ValidateConfigRequest, VisibleIf,
    CONFIG_SCHEMA_WIRE_VERSION, FRONTEND_RPC_VERSION,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};

#[allow(clippy::needless_update)]
fn catalog_entry() -> ModuleCatalogEntry {
    ModuleCatalogEntry {
        id: "com.test.demo".to_string(),
        version: "1.2.3".to_string(),
        stage: "Layer::Infill".to_string(),
        provenance: "integrated".to_string(),
        claims: vec!["claim:sparse-fill".to_string()],
        requires_claims: vec!["claim:top-fill".to_string()],
        pages: vec![CatalogPage {
            name: "status".to_string(),
            title: "Status".to_string(),
            entry: "pages/status.html".to_string(),
        }],
        region_splits: vec![CatalogRegionSplit {
            semantic: "material".to_string(),
            priority: 1000,
            value_type: "flag".to_string(),
        }],
        paint_only: true,
        display_name: Some("Demo Module".to_string()),
        description: Some("demo description".to_string()),
        author: Some("fixture".to_string()),
        license: Some("MIT".to_string()),
        ..Default::default()
    }
}

fn demo_doc() -> ConfigSchemaDoc {
    let field = FieldSchemaEntry {
        key: "spacing".to_string(),
        field_type: "float".to_string(),
        default: Some("0.4".to_string()),
        scope: "print".to_string(),
        internal: false,
        required: true,
        overridable_per_object: true,
        overridable_per_region: true,
        overridable_per_layer: false,
        value_labels: Some(BTreeMap::from([(
            "auto".to_string(),
            "Automatic".to_string(),
        )])),
        ui_placement: Some(UiPlacement {
            tab: "Infill".to_string(),
            section: Some("Pattern".to_string()),
            group: Some("Spacing".to_string()),
            order: 5,
        }),
        visible_if: Some(VisibleIf::All(vec![
            VisibleIf::Eq {
                key: "pattern".to_string(),
                value: json!("rectilinear"),
            },
            VisibleIf::Truthy {
                key: "enable_infill".to_string(),
                value: true,
            },
        ])),
        ..Default::default()
    };
    let host = HostSchemaEntry {
        key: "line_width".to_string(),
        field_type: "float".to_string(),
        default: Some("0.4".to_string()),
        scope: "print".to_string(),
        values: Vec::new(),
        overridable_per_object: true,
        overridable_per_region: true,
        overridable_per_layer: true,
        ..Default::default()
    };
    ConfigSchemaDoc::new(
        SchemaCapabilities { scad: true },
        vec![ModuleSchemaEntry {
            module: "com.test.demo".to_string(),
            fields: vec![field],
        }],
        vec![host],
        vec![catalog_entry()],
    )
}

fn demo_registry() -> ConfigSchemaRegistry {
    let mut entries = BTreeMap::new();
    entries.insert(
        "spacing".to_string(),
        ConfigFieldEntry {
            field_type: "float".to_string(),
            default: Some("0.2".to_string()),
            min: Some(0.0),
            max: Some(1.0),
            ..Default::default()
        },
    );
    let modules = vec![ModuleDeclaration {
        module_id: "com.test.demo".to_string(),
        schema: ConfigSchema { entries },
        claim_exclusive_group: None,
    }];
    assemble_registry(&modules, &HostChannels::from_live())
        .expect("demo registry assembles")
        .registry
}

#[test]
fn schema_doc_serializes_1_6_0_with_full_catalog_and_field_metadata() {
    let doc = demo_doc();
    assert_eq!(CONFIG_SCHEMA_WIRE_VERSION, "1.6.0");
    assert_eq!(doc.schema_version, "1.6.0");
    let value = serde_json::to_value(&doc).expect("schema doc serializes");
    assert_eq!(value["schema_version"], "1.6.0");
    assert_eq!(value["capabilities"]["scad"], true);

    // Backward-compatible 1.x halves keep their documented keys.
    let field = &value["schema"][0]["fields"][0];
    for key in [
        "key",
        "type",
        "default",
        "min",
        "max",
        "step",
        "display",
        "description",
        "group",
        "unit",
        "advanced",
        "values",
        "max_length",
        "min_list_length",
        "max_list_length",
        "tags",
        "scope",
    ] {
        assert!(
            field.get(key).is_some(),
            "legacy field key '{key}' must remain present"
        );
    }
    assert_eq!(field["scope"], "print");
    assert_eq!(field["internal"], false);
    assert_eq!(field["required"], true);
    assert_eq!(field["overridable_per_object"], true);
    assert_eq!(field["overridable_per_region"], true);
    assert_eq!(field["overridable_per_layer"], false);
    assert_eq!(field["value_labels"]["auto"], "Automatic");
    assert_eq!(field["ui_placement"]["tab"], "Infill");
    assert_eq!(field["ui_placement"]["section"], "Pattern");
    assert_eq!(field["ui_placement"]["group"], "Spacing");
    assert_eq!(field["ui_placement"]["order"], 5);
    assert_eq!(field["visible_if"]["all"][0]["eq"], "rectilinear");

    let host = &value["host"][0];
    for key in [
        "key",
        "type",
        "default",
        "scope",
        "display",
        "group",
        "unit",
        "description",
        "min",
        "max",
        "values",
        "advanced",
        "internal",
        "required",
        "overridable_per_object",
        "overridable_per_region",
        "overridable_per_layer",
        "value_labels",
        "ui_placement",
        "visible_if",
    ] {
        assert!(host.get(key).is_some(), "host entry must carry '{key}'");
    }

    let catalog = &value["modules"][0];
    for key in [
        "id",
        "version",
        "stage",
        "provenance",
        "claims",
        "requires_claims",
        "pages",
        "region_splits",
        "paint_only",
        "display_name",
        "description",
        "author",
        "license",
    ] {
        assert!(
            catalog.get(key).is_some(),
            "catalog entry must carry '{key}'"
        );
    }
    assert_eq!(catalog["id"], "com.test.demo");
    assert_eq!(catalog["version"], "1.2.3");
    assert_eq!(catalog["pages"][0]["entry"], "pages/status.html");
    assert_eq!(catalog["region_splits"][0]["value_type"], "flag");
    assert_eq!(catalog["paint_only"], true);
    assert_eq!(catalog["display_name"], "Demo Module");

    // Round-trip through serde preserves every typed metadata field.
    let round_tripped: ConfigSchemaDoc =
        serde_json::from_value(value).expect("schema doc deserializes");
    assert_eq!(round_tripped, doc);
}

#[test]
fn visible_if_predicates_round_trip_and_unknown_defaults_visible() {
    let lookups = |key: &str| match key {
        "pattern" => Some(json!("gyroid")),
        "wall_sequence" => Some(json!("InnerOuter")),
        "count" => Some(json!(0)),
        "mode" => Some(json!("b")),
        _ => None,
    };
    let eq = VisibleIf::from_json(&json!({"key": "wall_sequence", "eq": "InnerOuter"}));
    assert!(eq.evaluate(&lookups));
    let ne = VisibleIf::from_json(&json!({"key": "wall_sequence", "ne": "OuterInner"}));
    assert!(ne.evaluate(&lookups));
    let inside = VisibleIf::from_json(&json!({"key": "mode", "in": ["a", "b"]}));
    assert!(inside.evaluate(&lookups));
    let truthy = VisibleIf::from_json(&json!({"key": "count", "truthy": false}));
    assert!(truthy.evaluate(&lookups));
    let all = VisibleIf::from_json(&json!({
        "all": [
            {"key": "pattern", "eq": "gyroid"},
            {"key": "mode", "in": ["a", "b"]}
        ]
    }));
    assert!(all.evaluate(&lookups));
    let any = VisibleIf::from_json(&json!({
        "any": [
            {"key": "pattern", "eq": "grid"},
            {"key": "wall_sequence", "truthy": true}
        ]
    }));
    assert!(any.evaluate(&lookups));
    let false_all = VisibleIf::from_json(&json!({
        "all": [
            {"key": "pattern", "eq": "grid"},
            {"key": "wall_sequence", "eq": "InnerOuter"}
        ]
    }));
    assert!(!false_all.evaluate(&lookups));

    // Unknown predicate shapes survive round-trip verbatim and stay visible.
    let unknown_json = json!({"key": "speed", "greater_than": 50});
    let unknown = VisibleIf::from_json(&unknown_json);
    assert!(matches!(unknown, VisibleIf::Unknown(_)));
    assert!(unknown.evaluate(&lookups));
    assert_eq!(unknown.to_json(), unknown_json);

    let serialized = serde_json::to_string(&all).expect("predicate serializes");
    let reparsed: VisibleIf = serde_json::from_str(&serialized).expect("predicate deserializes");
    assert_eq!(reparsed, all);
}

struct RecordingBackend;

impl FrontendBackend for RecordingBackend {
    fn slice(
        &mut self,
        _request: SliceRequest,
        events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<SliceResponse, FrontendError> {
        events(FrontendEvent::new(FrontendEventPayload::Progress {
            phase: "layer".to_string(),
            layer: Some(0),
            total_layers: Some(1),
            fraction: Some(0.5),
            message: None,
        }));
        if cancel.load(Ordering::Relaxed) {
            return Err(FrontendError::cancelled());
        }
        Ok(SliceResponse {
            gcode: "; gcode\n".to_string(),
            layer_count: 1,
            wallclock_ms: 12,
            warnings: Vec::new(),
            ..Default::default()
        })
    }
}

#[test]
fn rpc_envelope_1_0_0_handles_catalog_and_config_schema_ops() {
    assert_eq!(FRONTEND_RPC_VERSION, "1.0.0");
    let mut session = FrontendSession::new(demo_doc());
    let cancel = Arc::new(AtomicBool::new(false));
    let mut events = Vec::new();

    let request_json = br#"{"rpc_version":"1.0.0","id":"req-1","op":"capabilities"}"#;
    let response = session.handle_json(request_json, &mut |event| events.push(event), &cancel);
    assert!(response.ok, "capabilities must succeed: {response:?}");
    assert_eq!(response.rpc_version, "1.0.0");
    assert_eq!(response.id.as_deref(), Some("req-1"));
    let result = response.result.expect("capabilities result");
    assert_eq!(result["rpc_version"], "1.0.0");
    assert_eq!(result["config_schema_version"], "1.6.0");
    assert_eq!(result["capabilities"]["scad"], true);

    let catalog = session
        .handle_json(
            br#"{"rpc_version":"1.0.0","id":"req-2","op":"catalog"}"#,
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(catalog[0]["id"], "com.test.demo");

    let schema_doc = session
        .handle_json(
            br#"{"rpc_version":"1.0.0","id":"req-3","op":"config-schema"}"#,
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(schema_doc["schema_version"], "1.6.0");
    assert_eq!(schema_doc["modules"][0]["id"], "com.test.demo");

    let bad_version = session.handle_json(
        br#"{"rpc_version":"2.0.0","id":"req-4","op":"catalog"}"#,
        &mut |_| {},
        &cancel,
    );
    assert!(!bad_version.ok);
    assert_eq!(
        bad_version.error.expect("error").code,
        "unsupported_rpc_version"
    );

    let invalid = session.handle_json(b"{not json", &mut |_| {}, &cancel);
    assert!(!invalid.ok);
    assert_eq!(invalid.error.expect("error").code, "invalid_request");

    let missing_backend = session.handle_json(
        br#"{"rpc_version":"1.0.0","op":"plugin-page-data","module_id":"com.x.y","page_id":"p"}"#,
        &mut |_| {},
        &cancel,
    );
    assert!(!missing_backend.ok);
    assert_eq!(
        missing_backend.error.expect("error").code,
        "backend_unavailable"
    );
}

trait ResponseExt {
    fn expect_ok(self) -> Value;
}

impl ResponseExt for slicer_frontend::FrontendResponse {
    fn expect_ok(self) -> Value {
        assert!(self.ok, "expected ok response, got error {:?}", self.error);
        self.result.expect("ok response must have a result")
    }
}

#[test]
fn rpc_request_round_trips_with_typed_operations_and_base64_model() {
    let validate = FrontendRequest {
        id: Some("v1".to_string()),
        operation: FrontendOperation::ValidateConfig(ValidateConfigRequest {
            config: json!({"spacing": 0.5}),
            strict: true,
        }),
        ..Default::default()
    };
    let text = serde_json::to_string(&validate).expect("request serializes");
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(value["rpc_version"], "1.0.0");
    assert_eq!(value["op"], "validate-config");
    let reparsed: FrontendRequest = serde_json::from_str(&text).expect("request parses");
    assert_eq!(reparsed, validate);

    let slice = FrontendRequest {
        id: Some("s1".to_string()),
        operation: FrontendOperation::Slice(SliceRequest {
            model: ModelPayload::new(vec![1_u8, 2, 3, 4]),
            ..Default::default()
        }),
        ..Default::default()
    };
    let text = serde_json::to_string(&slice).expect("slice request serializes");
    let value: Value = serde_json::from_str(&text).expect("valid JSON");
    assert_eq!(value["op"], "slice");
    assert!(
        value["model"]["bytes"].is_string(),
        "model bytes must be base64 on the wire"
    );
    let reparsed: FrontendRequest = serde_json::from_str(&text).expect("slice request parses");
    assert_eq!(reparsed, slice);
}

#[test]
fn session_validates_and_resolves_config_in_pure_core() {
    let registry = demo_registry();
    let mut session = FrontendSession::new(demo_doc()).with_registry(registry);
    let cancel = Arc::new(AtomicBool::new(false));

    let valid = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ValidateConfig(ValidateConfigRequest {
                config: json!({"spacing": 0.5}),
                strict: true,
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(valid["valid"], true);
    assert!(valid["registered_keys"].as_u64().unwrap_or(0) >= 1);

    let out_of_bounds = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ValidateConfig(ValidateConfigRequest {
                config: json!({"spacing": 5.0}),
                strict: true,
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(out_of_bounds["valid"], false);
    assert!(!out_of_bounds["errors"].as_array().unwrap().is_empty());

    let type_mismatch = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ValidateConfig(ValidateConfigRequest {
                config: json!({"spacing": "not-a-number"}),
                strict: true,
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(type_mismatch["valid"], false);

    let unknown_lenient = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ValidateConfig(ValidateConfigRequest {
                config: json!({"totally_unknown_key": 1}),
                strict: false,
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(
        unknown_lenient["valid"], true,
        "lenient unknown-key validation must pass: {unknown_lenient}"
    );
    assert_eq!(unknown_lenient["warnings"][0]["code"], "unrecognized_key");

    let unknown_strict = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ValidateConfig(ValidateConfigRequest {
                config: json!({"totally_unknown_key": 1}),
                strict: true,
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(unknown_strict["valid"], false);
    assert_eq!(unknown_strict["errors"][0]["code"], "unrecognized_key");

    let resolved = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ResolveConfig(ResolveConfigRequest {
                config: json!({"spacing": 0.5}),
                target: ConfigResolutionTarget::default(),
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(resolved["resolved"]["spacing"], 0.5);
    assert!(resolved["resolved_key_count"].as_u64().unwrap_or(0) > 1);

    let default_resolved = session
        .handle_request(
            FrontendRequest::new(FrontendOperation::ResolveConfig(ResolveConfigRequest {
                config: json!({}),
                ..Default::default()
            })),
            &mut |_| {},
            &cancel,
        )
        .expect_ok();
    assert_eq!(
        default_resolved["resolved"]["spacing"], 0.2,
        "registry default must be seeded when the config is empty"
    );
}

#[test]
fn session_streams_progress_events_and_honors_cancel_token() {
    let mut session = FrontendSession::new(demo_doc()).with_backend(Box::new(RecordingBackend));
    let cancel = Arc::new(AtomicBool::new(false));
    let mut events = Vec::new();
    let response = session.handle_request(
        FrontendRequest::new(FrontendOperation::Slice(SliceRequest::default())).with_id("slice-1"),
        &mut |event| events.push(event),
        &cancel,
    );
    assert!(response.ok);
    let result = response.result.expect("slice result");
    assert_eq!(result["gcode"], "; gcode\n");
    assert_eq!(result["layer_count"], 1);
    assert_eq!(events.len(), 3, "started + progress + completed");
    assert!(matches!(
        events[0].payload,
        FrontendEventPayload::Started { .. }
    ));
    assert!(matches!(
        events[1].payload,
        FrontendEventPayload::Progress { .. }
    ));
    assert!(matches!(
        events[2].payload,
        FrontendEventPayload::Completed { .. }
    ));
    assert_eq!(
        events
            .iter()
            .map(|event| event.sequence)
            .collect::<Vec<_>>(),
        vec![1, 2, 3]
    );
    assert!(events
        .iter()
        .all(|event| event.rpc_version == FRONTEND_RPC_VERSION));
    let event_json = serde_json::to_value(&events[1]).expect("event serializes");
    assert_eq!(event_json["rpc_version"], "1.0.0");
    assert_eq!(event_json["event"], "progress");
    assert_eq!(event_json["layer"], 0);

    let cancelled = Arc::new(AtomicBool::new(true));
    let mut cancel_events = Vec::new();
    let response = session.handle_request(
        FrontendRequest::new(FrontendOperation::Slice(SliceRequest::default())),
        &mut |event| cancel_events.push(event),
        &cancelled,
    );
    assert!(!response.ok);
    assert_eq!(response.error.expect("error").code, "cancelled");
    assert!(matches!(
        cancel_events.last().expect("cancelled event").payload,
        FrontendEventPayload::Cancelled { .. }
    ));

    // Cancel token set mid-flight by the backend result still maps to cancelled.
    let mut cancelled_after =
        FrontendSession::new(demo_doc()).with_backend(Box::new(CancelDuringSlice));
    let cancel = Arc::new(AtomicBool::new(false));
    let response = cancelled_after.handle_request(
        FrontendRequest::new(FrontendOperation::Slice(SliceRequest::default())),
        &mut |_| {},
        &cancel,
    );
    assert!(!response.ok);
    assert_eq!(response.error.expect("error").code, "cancelled");
}

struct CancelDuringSlice;

impl FrontendBackend for CancelDuringSlice {
    fn slice(
        &mut self,
        _request: SliceRequest,
        _events: &mut dyn FnMut(FrontendEvent),
        cancel: &Arc<AtomicBool>,
    ) -> Result<SliceResponse, FrontendError> {
        cancel.store(true, Ordering::Relaxed);
        Ok(SliceResponse::default())
    }
}

#[test]
fn catalog_entry_metadata_is_optional_and_omitted_fields_serialize_null() {
    let minimal = ModuleCatalogEntry {
        id: "com.test.minimal".to_string(),
        version: "0.1.0".to_string(),
        stage: "Layer::Infill".to_string(),
        provenance: "external".to_string(),
        ..Default::default()
    };
    let value = serde_json::to_value(&minimal).expect("catalog entry serializes");
    assert_eq!(value["id"], "com.test.minimal");
    assert!(value["display_name"].is_null());
    assert!(value["description"].is_null());
    assert!(value["author"].is_null());
    assert!(value["license"].is_null());
    assert_eq!(value["pages"], json!([]));
    assert_eq!(value["region_splits"], json!([]));
    assert_eq!(value["paint_only"], false);
}

#[test]
fn field_metadata_override_granularity_honors_denied_scopes_and_module_lists() {
    let denied = vec![
        "object".to_string(),
        "layer_range".to_string(),
        "modifier".to_string(),
    ];
    let metadata = FieldMetadata::default();
    assert_eq!(
        metadata.override_granularity("k", &denied, &[], &[]),
        (false, false, false)
    );
    assert_eq!(
        metadata.override_granularity("k", &[], &[], &[]),
        (true, true, true)
    );
    let listed = FieldMetadata::default();
    assert_eq!(
        listed.override_granularity("k", &["object".to_string()], &["k".to_string()], &[]),
        (false, true, false)
    );
    let explicit = FieldMetadata {
        overridable_per_object: Some(false),
        overridable_per_region: Some(false),
        overridable_per_layer: Some(true),
        ..Default::default()
    };
    assert_eq!(
        explicit.override_granularity("k", &[], &[], &[]),
        (false, false, true)
    );
}

#[test]
fn ticket_05_lifecycle_fields_and_claim_catalog_round_trip() {
    let mut doc = demo_doc();
    doc.modules[0].toggleable = true;
    doc.modules[0].enabled_by_default = true;
    doc.modules[0].enabled = true;
    // exhaustive: claim catalog contract names every wire field.
    let claim = ClaimCatalogEntry {
        claim_id: "claim:sparse-fill".to_owned(),
        display_name: "Sparse fill".to_owned(),
        candidates: vec!["com.test.demo".to_owned(), "com.test.other".to_owned()],
        default_holder: "com.test.demo".to_owned(),
        region_overridable: true,
        selectable: true,
    };
    doc.claims = vec![claim];
    doc.apply_disabled_modules(["com.test.demo"]);

    let value = serde_json::to_value(&doc).expect("lifecycle catalog serializes");
    assert_eq!(value["modules"][0]["enabled"], false);
    assert_eq!(value["modules"][0]["toggleable"], true);
    assert_eq!(value["modules"][0]["enabled_by_default"], true);
    assert_eq!(value["claims"][0]["claim_id"], "claim:sparse-fill");
    assert_eq!(value["claims"][0]["candidates"][1], "com.test.other");
    assert_eq!(value["claims"][0]["default_holder"], "com.test.demo");
    assert_eq!(value["claims"][0]["region_overridable"], true);
    assert_eq!(value["claims"][0]["selectable"], true);

    let request = SliceRequest {
        disabled_modules: vec!["com.test.demo".to_owned()],
        claim_holders: BTreeMap::from([(
            "claim:sparse-fill".to_owned(),
            "com.test.other".to_owned(),
        )]),
        ..Default::default()
    };
    let encoded = serde_json::to_string(&request).expect("slice request serializes");
    let decoded: SliceRequest = serde_json::from_str(&encoded).expect("slice request parses");
    assert_eq!(decoded, request);
}

#[test]
fn slice_config_disabled_modules_update_the_visible_catalog() {
    let mut session = FrontendSession::new(demo_doc()).with_backend(Box::new(RecordingBackend));
    let response = session.handle_request(
        FrontendRequest::new(FrontendOperation::Slice(SliceRequest {
            config: json!({"pnp_disabled_modules": ["com.test.demo"]}),
            ..Default::default()
        })),
        &mut |_| {},
        &Arc::new(AtomicBool::new(false)),
    );
    assert!(response.ok, "slice should succeed: {response:?}");
    assert!(!session.schema_doc().modules[0].enabled);
}
