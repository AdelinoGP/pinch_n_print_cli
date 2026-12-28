//! Contract tests for canonical PnP profiles and the in-memory Orca adapter.

use std::collections::BTreeMap;

use serde_json::{json, Value};
use slicer_config::profile::{
    diff_profiles, import_orca_profile, import_orca_profile_chain, layer_profiles, resolve_profile,
    resolve_profile_stack, validate_profile, LayerRangeOverride, PnpProfile, PnpProfileRegistry,
    ProfileError, ProfileKind, ProfileLayer, ProfileOverrides, ProfileSettings,
    MAX_PROFILE_INHERITANCE_DEPTH, PNP_PROFILE_SCHEMA_VERSION,
};
#[cfg(feature = "starter-profiles")]
use slicer_config::profile::{starter_profiles, STARTER_PROFILES_JSON};
use slicer_config::{assemble_registry, ConfigSchemaRegistry, HostChannels};

fn settings(entries: &[(&str, Value)]) -> ProfileSettings {
    entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), value.clone()))
        .collect()
}

fn profile(id: &str, kind: ProfileKind, values: ProfileSettings) -> PnpProfile {
    PnpProfile::new(id, id, kind, values)
}

fn child(id: &str, parent: &str, kind: ProfileKind, values: ProfileSettings) -> PnpProfile {
    PnpProfile {
        inherits: Some(parent.to_owned()),
        ..profile(id, kind, values)
    }
}

fn live_registry() -> ConfigSchemaRegistry {
    assemble_registry(&[], &HostChannels::from_live())
        .expect("live host registry assembles")
        .registry
}

#[test]
fn canonical_profile_round_trip_preserves_unknown_values_and_warns() {
    let registry = live_registry();
    let mut original = profile(
        "future",
        ProfileKind::Process,
        settings(&[
            ("line_width", json!(0.45)),
            ("future_module_setting", json!({"nested": [1, true, null]})),
        ]),
    );
    original.unknown_settings = settings(&[("absent_module_setting", json!(["keep", 2]))]);
    original
        .additional_fields
        .insert("future_field".to_owned(), json!({"x": 1}));

    let validated = validate_profile(&original, &registry, false).expect("lenient validation");
    assert_eq!(
        validated.profile.settings.get("line_width"),
        Some(&json!(0.45))
    );
    assert!(!validated
        .profile
        .settings
        .contains_key("future_module_setting"));
    assert_eq!(
        validated
            .profile
            .unknown_settings
            .get("future_module_setting"),
        original.settings.get("future_module_setting")
    );
    assert_eq!(
        validated
            .profile
            .unknown_settings
            .get("absent_module_setting"),
        original.unknown_settings.get("absent_module_setting")
    );
    assert_eq!(validated.diagnostics.len(), 2);
    assert!(validated
        .diagnostics
        .iter()
        .all(|diagnostic| diagnostic.code == "unknown_setting"));

    let encoded = serde_json::to_vec(&validated.profile).expect("profile serializes");
    let decoded: PnpProfile = serde_json::from_slice(&encoded).expect("profile round-trips");
    assert_eq!(decoded, validated.profile);
    assert_eq!(
        decoded.additional_fields.get("future_field"),
        Some(&json!({"x": 1}))
    );

    let strict = validate_profile(&original, &registry, true).expect_err("strict must reject");
    match strict {
        ProfileError::UnknownSettings { keys } => {
            assert_eq!(keys, vec!["absent_module_setting", "future_module_setting"]);
        }
        other => panic!("unexpected strict error: {other}"),
    }
}

#[test]
fn missing_schema_version_defaults_to_the_canonical_version() {
    let decoded: PnpProfile = serde_json::from_value(json!({
        "id": "versioned",
        "name": "Versioned",
        "kind": "process",
        "settings": {}
    }))
    .expect("canonical fields deserialize");
    assert_eq!(decoded.schema_version, PNP_PROFILE_SCHEMA_VERSION);
}

#[test]
fn registered_preserved_keys_become_live_and_live_values_win() {
    let registry = live_registry();
    let mut original = profile(
        "reactivated",
        ProfileKind::Process,
        settings(&[("line_width", json!(0.5))]),
    );
    original.unknown_settings =
        settings(&[("line_width", json!(0.7)), ("layer_height", json!(0.25))]);
    let validated =
        validate_profile(&original, &registry, true).expect("registered keys pass strict");
    assert_eq!(
        validated.profile.settings.get("line_width"),
        Some(&json!(0.5))
    );
    assert_eq!(
        validated.profile.settings.get("layer_height"),
        Some(&json!(0.25))
    );
    assert!(validated.profile.unknown_settings.is_empty());
    assert!(validated.diagnostics.is_empty());
}

#[test]
fn inheritance_flattens_single_parent_chains_by_kind() {
    let base = profile(
        "base",
        ProfileKind::Printer,
        settings(&[("base_only", json!(1)), ("shared", json!("base"))]),
    );
    let middle = PnpProfile {
        name: "Middle Parent".to_owned(),
        ..child(
            "middle",
            "base",
            ProfileKind::Printer,
            settings(&[("middle_only", json!(2)), ("shared", json!("middle"))]),
        )
    };
    let leaf = child(
        "leaf",
        "Middle Parent",
        ProfileKind::Printer,
        settings(&[("leaf_only", json!(3))]),
    );

    let resolved = resolve_profile(&[leaf, middle, base], "leaf").expect("chain resolves");
    assert_eq!(resolved.id, "leaf");
    assert_eq!(resolved.inherits, None);
    assert_eq!(
        resolved.settings,
        settings(&[
            ("base_only", json!(1)),
            ("leaf_only", json!(3)),
            ("middle_only", json!(2)),
            ("shared", json!("middle")),
        ])
    );
}

#[test]
fn inheritance_reports_missing_parents_cycles_and_kind_mismatches() {
    let missing = child(
        "missing",
        "absent",
        ProfileKind::Filament,
        ProfileSettings::new(),
    );
    assert!(matches!(
        resolve_profile(&[missing], "missing"),
        Err(ProfileError::ParentMissing { .. })
    ));

    let first = child(
        "first",
        "second",
        ProfileKind::Process,
        ProfileSettings::new(),
    );
    let second = child(
        "second",
        "first",
        ProfileKind::Process,
        ProfileSettings::new(),
    );
    match resolve_profile(&[first, second], "first") {
        Err(ProfileError::Cycle { chain }) => {
            assert_eq!(chain, vec!["first", "second", "first"]);
        }
        other => panic!("expected cycle, got {other:?}"),
    }

    let printer = profile("printer", ProfileKind::Printer, ProfileSettings::new());
    let wrong_parent = child(
        "process",
        "printer",
        ProfileKind::Process,
        ProfileSettings::new(),
    );
    assert!(matches!(
        resolve_profile(&[printer, wrong_parent], "process"),
        Err(ProfileError::KindMismatch { .. })
    ));
}

#[test]
fn inheritance_depth_sixteen_is_allowed_and_seventeen_is_rejected() {
    let mut profiles = vec![profile(
        "p00",
        ProfileKind::Process,
        settings(&[("depth", json!(0))]),
    )];
    for index in 1..=MAX_PROFILE_INHERITANCE_DEPTH + 1 {
        profiles.push(child(
            &format!("p{index:02}"),
            &format!("p{:02}", index - 1),
            ProfileKind::Process,
            settings(&[("depth", json!(index))]),
        ));
    }
    let at_limit = resolve_profile(&profiles, &format!("p{MAX_PROFILE_INHERITANCE_DEPTH:02}"))
        .expect("sixteen edges are allowed");
    assert_eq!(
        at_limit.settings.get("depth"),
        Some(&json!(MAX_PROFILE_INHERITANCE_DEPTH))
    );
    assert!(matches!(
        resolve_profile(&profiles, "p17"),
        Err(ProfileError::MaxDepthExceeded { max_depth: 16, .. })
    ));
}

#[test]
fn profile_diff_covers_added_removed_changed_and_unknown_settings() {
    let mut base = profile(
        "base",
        ProfileKind::Process,
        settings(&[
            ("same", json!(1)),
            ("changed", json!(2)),
            ("removed", json!(3)),
        ]),
    );
    base.unknown_settings = settings(&[("future", json!("base"))]);
    let mut current = profile(
        "current",
        ProfileKind::Process,
        settings(&[
            ("same", json!(1)),
            ("changed", json!(4)),
            ("added", json!(5)),
        ]),
    );
    current.unknown_settings = settings(&[("future", json!("current"))]);

    let diff = diff_profiles(&current, &base);
    assert_eq!(diff.added.get("added"), Some(&json!(5)));
    assert_eq!(diff.removed.get("removed"), Some(&json!(3)));
    assert_eq!(
        diff.changed.get("changed").map(|change| &change.base),
        Some(&json!(2))
    );
    assert_eq!(
        diff.changed.get("changed").map(|change| &change.current),
        Some(&json!(4))
    );
    assert_eq!(
        diff.changed.get("future").map(|change| &change.current),
        Some(&json!("current"))
    );
    assert!(!diff.changed.contains_key("same"));
}

#[test]
fn layering_uses_canonical_precedence_and_projects_each_filament_tool() {
    let defaults = ProfileLayer::RegistryDefaults(settings(&[
        ("winner", json!("defaults")),
        ("default_only", json!(0)),
        ("unset_me", json!("default")),
    ]));
    let printer = ProfileLayer::Printer(profile(
        "printer",
        ProfileKind::Printer,
        settings(&[("winner", json!("printer")), ("unset_me", json!("printer"))]),
    ));
    let filament_zero = ProfileLayer::Filament {
        tool_index: 0,
        profile: profile(
            "filament-zero",
            ProfileKind::Filament,
            settings(&[
                ("winner", json!("filament-zero")),
                ("filament_trace", json!("zero")),
            ]),
        ),
    };
    let filament_one = ProfileLayer::Filament {
        tool_index: 1,
        profile: profile(
            "filament-one",
            ProfileKind::Filament,
            settings(&[
                ("winner", json!("filament-one")),
                ("filament_trace", json!("one")),
            ]),
        ),
    };
    let process = ProfileLayer::Process(profile(
        "process",
        ProfileKind::Process,
        settings(&[("winner", json!("process"))]),
    ));
    let project = ProfileLayer::Project(settings(&[("winner", json!("project"))]));
    let request = ProfileLayer::Request(settings(&[("winner", json!("request"))]));
    let object = ProfileLayer::PerObject {
        object_id: "object".to_owned(),
        settings: settings(&[("winner", json!("object"))]),
    };
    // exhaustive: the precedence fixture intentionally names every modifier field
    let modifier = ProfileLayer::ModifierVolume {
        object_id: "object".to_owned(),
        modifier_id: "modifier".to_owned(),
        settings: settings(&[("winner", json!("modifier"))]),
    };
    let layer = ProfileLayer::LayerRange(LayerRangeOverride {
        object_id: "object".to_owned(),
        min_z: 1.0,
        max_z: 2.0,
        settings: settings(&[("winner", json!("layer")), ("unset_me", Value::Null)]),
        ..Default::default()
    });
    let layers = vec![
        layer,
        request,
        filament_one,
        printer,
        modifier,
        defaults,
        process,
        filament_zero,
        object,
        project,
    ];

    let resolved = layer_profiles(None, &layers, false).expect("layers resolve");
    assert_eq!(resolved.settings.get("winner"), Some(&json!("layer")));
    assert_eq!(resolved.settings.get("default_only"), Some(&json!(0)));
    assert!(!resolved.settings.contains_key("unset_me"));
    assert_eq!(
        resolved.settings.get("filament_trace"),
        Some(&json!("zero"))
    );
    assert_eq!(
        resolved
            .per_tool
            .get(&0)
            .and_then(|tool| tool.settings.get("filament_trace")),
        Some(&json!("zero"))
    );
    assert_eq!(
        resolved
            .per_tool
            .get(&1)
            .and_then(|tool| tool.settings.get("filament_trace")),
        Some(&json!("one"))
    );
    assert_eq!(
        resolved.applied_layers,
        vec![
            "registry_defaults",
            "printer:printer",
            "filament:0:filament-zero",
            "filament:1:filament-one",
            "process:process",
            "project",
            "request",
            "object:object",
            "modifier:object:modifier",
            "layer_range:object:1:2",
        ]
    );
}

#[test]
fn high_level_stack_resolves_profiles_and_spatial_selectors() {
    let registry = live_registry();
    let profiles = PnpProfileRegistry::from_profiles(vec![
        profile(
            "printer",
            ProfileKind::Printer,
            settings(&[("line_width", json!(0.5))]),
        ),
        profile(
            "filament",
            ProfileKind::Filament,
            settings(&[("line_width", json!(0.6))]),
        ),
        profile(
            "process",
            ProfileKind::Process,
            settings(&[("line_width", json!(0.7))]),
        ),
    ])
    .expect("profile registry");
    // exhaustive: the spatial-selector contract intentionally names every override field
    let overrides = ProfileOverrides {
        project: settings(&[("line_width", json!(0.8))]),
        request: settings(&[("line_width", json!(0.9))]),
        per_object: BTreeMap::from([(
            "object".to_owned(),
            settings(&[("line_width", json!(1.0))]),
        )]),
        modifier_volumes: BTreeMap::from([(
            "modifier".to_owned(),
            settings(&[("line_width", json!(1.1))]),
        )]),
        layer_ranges: vec![LayerRangeOverride {
            object_id: "object".to_owned(),
            min_z: 0.0,
            max_z: 2.0,
            settings: settings(&[("line_width", json!(1.2))]),
            ..Default::default()
        }],
        object_id: Some("object".to_owned()),
        modifier_ids: vec!["modifier".to_owned()],
        layer_top_z: Some(1.0),
    };
    let resolved = resolve_profile_stack(
        Some(&registry),
        &profiles,
        Some("printer"),
        &["filament".to_owned()],
        Some("process"),
        &overrides,
        false,
    )
    .expect("high-level stack resolves");
    assert_eq!(resolved.settings.get("line_width"), Some(&json!(1.2)));
    assert!(resolved.settings.contains_key("enable_support"));

    let without_spatial = resolve_profile_stack(
        Some(&registry),
        &profiles,
        Some("printer"),
        &["filament".to_owned()],
        Some("process"),
        &ProfileOverrides::default(),
        false,
    )
    .expect("base stack resolves");
    assert_eq!(
        without_spatial.settings.get("line_width"),
        Some(&json!(0.7))
    );
}

#[test]
fn orca_import_resolves_out_of_order_parents_and_normalizes_array_quirks() {
    let parent = serde_json::to_vec(&json!({
        "type": "machine",
        "name": "Base",
        "setting_id": "BASE",
        "from": "system",
        "instantiation": "false",
        "nozzle_diameter": ["0.4"],
        "printable_height": "250",
        "machine_max_speed_x": ["100", "200"]
    }))
    .expect("parent JSON");
    let child = serde_json::to_vec(&json!({
        "type": "machine",
        "name": "Child",
        "setting_id": "CHILD",
        "inherits": "Base",
        "compatible_printers": [],
        "compatible_printers_condition": "num_extruders > 1",
        "nozzle_diameter": ["0.6"],
        "custom_bool": ["true"],
        "custom_false": ["false"],
        "custom_nil": ["nil"],
        "single_number": ["42"],
        "single_string": ["hello"],
        "multi_with_nil": ["1", "nil", "2"]
    }))
    .expect("child JSON");

    let imported = import_orca_profile_chain(&[child.as_slice(), parent.as_slice()])
        .expect("out-of-order chain imports");
    assert_eq!(imported.len(), 2);
    let resolved = &imported[0];
    assert_eq!(resolved.id, "CHILD");
    assert_eq!(resolved.kind, ProfileKind::Printer);
    assert_eq!(resolved.inherits, None);
    assert_eq!(resolved.settings.get("nozzle_diameter"), Some(&json!(0.6)));
    assert_eq!(resolved.settings.get("printable_height"), Some(&json!(250)));
    assert_eq!(
        resolved.settings.get("machine_max_speed_x"),
        Some(&json!([100, 200]))
    );
    assert_eq!(resolved.settings.get("custom_bool"), Some(&json!(true)));
    assert_eq!(resolved.settings.get("custom_false"), Some(&json!(false)));
    assert_eq!(resolved.settings.get("single_number"), Some(&json!(42)));
    assert_eq!(
        resolved.settings.get("single_string"),
        Some(&json!("hello"))
    );
    assert_eq!(
        resolved.settings.get("multi_with_nil"),
        Some(&json!([1, 2]))
    );
    assert!(!resolved.settings.contains_key("custom_nil"));
    assert!(!resolved.settings.contains_key("instantiation"));
    assert_eq!(
        resolved
            .compatible_printers
            .as_ref()
            .map(|predicate| predicate.as_json()),
        Some(&json!("num_extruders > 1"))
    );
    assert_eq!(
        imported[1].additional_fields.get("instantiation"),
        Some(&json!("false"))
    );

    assert!(matches!(
        import_orca_profile(&child),
        Err(ProfileError::ParentMissing { .. })
    ));
    assert_eq!(
        import_orca_profile(&parent)
            .expect("root imports alone")
            .settings
            .get("nozzle_diameter"),
        Some(&json!(0.4))
    );
}

#[test]
fn orca_import_supports_filament_and_process_documents() {
    let filament = serde_json::to_vec(&json!({
        "type": "filament",
        "name": "Generic PLA",
        "nozzle_temperature": ["220"],
        "activate_air_filtration": ["false"]
    }))
    .expect("filament JSON");
    let process = serde_json::to_vec(&json!({
        "type": "process",
        "name": "0.20mm Standard",
        "layer_height": "0.2",
        "enable_support": "true"
    }))
    .expect("process JSON");
    let imported = import_orca_profile_chain(&[filament.as_slice(), process.as_slice()])
        .expect("filament and process import");
    assert_eq!(imported[0].kind, ProfileKind::Filament);
    assert_eq!(imported[0].id, "generic-pla");
    assert_eq!(
        imported[0].settings.get("nozzle_temperature"),
        Some(&json!(220))
    );
    assert_eq!(
        imported[0].settings.get("activate_air_filtration"),
        Some(&json!(false))
    );
    assert_eq!(imported[1].kind, ProfileKind::Process);
    assert_eq!(imported[1].settings.get("layer_height"), Some(&json!(0.2)));
    assert_eq!(
        imported[1].settings.get("enable_support"),
        Some(&json!(true))
    );
}

#[cfg(feature = "starter-profiles")]
#[test]
fn starter_corpus_has_sixteen_profiles_under_35_kib_and_resolves() {
    let profiles = starter_profiles().expect("starter corpus parses");
    assert_eq!(profiles.len(), 16);
    assert!(STARTER_PROFILES_JSON.len() < 35 * 1024);
    let registry = PnpProfileRegistry::from_profiles(profiles.iter().cloned())
        .expect("starter IDs are unique");
    for profile in &profiles {
        registry
            .resolve(&profile.id)
            .unwrap_or_else(|error| panic!("starter {} must resolve: {error}", profile.id));
    }

    let printer_names: Vec<&str> = profiles
        .iter()
        .filter(|profile| profile.kind == ProfileKind::Printer && !profile.id.ends_with("base"))
        .map(|profile| profile.name.as_str())
        .collect();
    assert_eq!(
        printer_names,
        vec!["Generic FFF 0.4 mm", "Generic FFF 0.6 mm"]
    );
    for material in ["Generic PLA", "Generic PETG", "Generic ABS", "Generic TPU"] {
        assert!(profiles
            .iter()
            .any(|profile| { profile.kind == ProfileKind::Filament && profile.name == material }));
    }
    for quality in [
        "0.12 mm Fine",
        "0.16 mm Standard",
        "0.20 mm Standard",
        "0.28 mm Extra Draft",
    ] {
        assert!(profiles
            .iter()
            .any(|profile| { profile.kind == ProfileKind::Process && profile.name == quality }));
    }
}
