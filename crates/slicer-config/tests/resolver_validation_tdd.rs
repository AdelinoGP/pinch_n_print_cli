//! Public-boundary regressions: ingestion must not depend on scheduler adapters.

use std::collections::{BTreeMap, HashMap};

use slicer_config::ResolutionError;
use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ConfigScope,
    ExpansionContext, HostChannels, ModuleDeclaration, ResolutionTarget,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigResolutionError, ConfigValue};

fn registry(entries: BTreeMap<String, ConfigFieldEntry>) -> ConfigSchemaRegistry {
    assemble_registry(
        &[ModuleDeclaration {
            module_id: "dev.pinch.test.resolver-validation".to_owned(),
            schema: ConfigSchema { entries },
            ..ModuleDeclaration::default()
        }],
        &HostChannels::from_live(),
    )
    .expect("fixture registry must assemble")
    .registry
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

#[test]
fn live_wall_speed_schema_admits_auto_zero_and_has_no_upper_bound() {
    // Wayfinder ticket 169: the live `classic-perimeters` manifest re-declared
    // the invented `max = 300.0` on these three host-owned speeds after ticket
    // 113 retired it. Canonical `PrintConfigDef::init_fff_params`
    // (`PrintConfig.cpp`) declares `min = 1` and no maximum on any speed, and
    // the host table (`SPEED_BOUNDS`) leaves all three unbounded with the 0.0
    // volumetric AUTO floor (ADR-0072). The manifest may therefore declare no
    // max; a value above the retired cap must resolve.
    let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/classic-perimeters/classic-perimeters.toml");
    let manifest: toml::Value = std::fs::read_to_string(manifest_path)
        .unwrap()
        .parse()
        .unwrap();
    let entries = ["outer_wall_speed", "inner_wall_speed", "gap_infill_speed"]
        .into_iter()
        .map(|key| {
            let field = &manifest["config"]["schema"][key];
            assert!(
                field.get("max").is_none(),
                "{key} must declare no maximum — canonical has none and the \
                 host table is the bound authority"
            );
            (
                key.to_owned(),
                ConfigFieldEntry {
                    field_type: field["type"].as_str().unwrap().to_owned(),
                    min: Some(field["min"].as_float().unwrap()),
                    max: None,
                    ..ConfigFieldEntry::default()
                },
            )
        })
        .collect();
    let registry = registry(entries);
    for key in ["outer_wall_speed", "inner_wall_speed", "gap_infill_speed"] {
        for value in [0.0, 30.0, -1.0, 400.0] {
            let mut ingestor = ConfigIngestor::new(&registry);
            ingestor
                .ingest_flat(&HashMap::from([(
                    key.to_owned(),
                    ConfigValue::Float(value),
                )]))
                .unwrap();
            let result = resolve_scope_stack(
                &registry,
                &ingestor.finish().scoped,
                &ResolutionTarget::default(),
                &expansion(),
            );
            if value < 0.0 {
                assert!(
                    matches!(
                        result,
                        Err(ResolutionError::Application(
                            ConfigResolutionError::OutOfRange { .. }
                        ))
                    ),
                    "{key}={value}: {result:?}"
                );
            } else {
                let resolved = result.expect("zero AUTO and explicit speeds must resolve");
                assert_eq!(
                    resolved.to_config_map().get(key),
                    Some(&ConfigValue::Float(value))
                );
            }
        }
    }
}

#[test]
fn ingested_aliases_resolve_at_public_boundary_and_preserve_scope_precedence() {
    let registry = registry(BTreeMap::new());
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_delta(
            ConfigScope::Global,
            &HashMap::from([
                (
                    "initial_layer_line_width".to_owned(),
                    ConfigValue::Float(0.8),
                ),
                (
                    "support_threshold_angle".to_owned(),
                    ConfigValue::Float(50.0),
                ),
            ]),
        )
        .unwrap();
    ingestor
        .ingest_delta(
            ConfigScope::Object("obj".to_owned()),
            &HashMap::from([
                ("first_layer_line_width".to_owned(), ConfigValue::Float(0.5)),
                (
                    "support_overhang_angle".to_owned(),
                    ConfigValue::Float(30.0),
                ),
            ]),
        )
        .unwrap();
    let resolved = resolve_scope_stack(
        &registry,
        &ingestor.finish().scoped,
        &ResolutionTarget {
            object_id: "obj".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("ingested legacy aliases must resolve without scheduler preparation");
    assert_eq!(resolved.initial_layer_line_width.value, 0.5);
    assert!(!resolved.initial_layer_line_width.is_percent);
    assert_eq!(resolved.support_threshold_angle, 30.0);
    assert!(!resolved.extensions.contains_key("first_layer_line_width"));
    assert!(!resolved.extensions.contains_key("support_overhang_angle"));
}

#[test]
fn legacy_registry_default_does_not_seed_a_stale_second_typed_identity() {
    let registry = registry(BTreeMap::from([(
        "support_overhang_angle".to_owned(),
        ConfigFieldEntry {
            field_type: "float".to_owned(),
            default: Some("30".to_owned()),
            ..Default::default()
        },
    )]));
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_delta(
            ConfigScope::Object("obj".to_owned()),
            &HashMap::from([(
                "support_threshold_angle".to_owned(),
                ConfigValue::Float(47.0),
            )]),
        )
        .unwrap();
    let resolved = resolve_scope_stack(
        &registry,
        &ingestor.finish().scoped,
        &ResolutionTarget {
            object_id: "obj".to_owned(),
            ..Default::default()
        },
        &expansion(),
    )
    .unwrap();
    assert_eq!(resolved.support_threshold_angle, 47.0);
    assert!(!resolved.extensions.contains_key("support_overhang_angle"));
    assert!(!resolved
        .to_config_map()
        .contains_key("support_overhang_angle"));
}

#[test]
fn both_alias_spellings_in_one_scope_are_rejected_even_with_equal_values() {
    let registry = registry(BTreeMap::new());
    for (legacy, canonical, value) in [
        (
            "first_layer_line_width",
            "initial_layer_line_width",
            ConfigValue::Float(0.5),
        ),
        (
            "support_overhang_angle",
            "support_threshold_angle",
            ConfigValue::Float(30.0),
        ),
    ] {
        let mut ingestor = ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                ConfigScope::Global,
                &HashMap::from([
                    (legacy.to_owned(), value.clone()),
                    (canonical.to_owned(), value),
                ]),
            )
            .unwrap();
        let error = resolve_scope_stack(
            &registry,
            &ingestor.finish().scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("both spellings must be rejected independently of their values");
        assert_eq!(
            error,
            ResolutionError::Application(ConfigResolutionError::TypeMismatch {
                key: format!("{canonical} and {legacy}"),
                expected: "one config key",
                actual: "both config keys supplied".to_owned(),
            })
        );
    }
}

#[test]
fn typed_layer_height_obeys_registry_maximum_before_application() {
    let registry = registry(BTreeMap::from([(
        "layer_height".to_owned(),
        ConfigFieldEntry {
            field_type: "float".to_owned(),
            min: Some(0.0),
            max: Some(1.0),
            ..ConfigFieldEntry::default()
        },
    )]));
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_delta(
            ConfigScope::Global,
            &HashMap::from([("layer_height".to_owned(), ConfigValue::Float(2.0))]),
        )
        .unwrap();
    let error = resolve_scope_stack(
        &registry,
        &ingestor.finish().scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("typed fields must not bypass registry bounds");
    assert_eq!(
        error,
        ResolutionError::Application(ConfigResolutionError::OutOfRange {
            key: "layer_height".to_owned(),
            value: 2.0,
            min: Some(0.0),
            max: Some(1.0),
            index: None,
        })
    );
}

#[test]
fn negative_wall_loops_is_rejected_before_unsigned_cast() {
    let registry = registry(BTreeMap::from([(
        "wall_loops".to_owned(),
        ConfigFieldEntry {
            field_type: "int".to_owned(),
            min: Some(0.0),
            ..ConfigFieldEntry::default()
        },
    )]));
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_delta(
            ConfigScope::Global,
            &HashMap::from([("wall_loops".to_owned(), ConfigValue::Int(-1))]),
        )
        .unwrap();
    let error = resolve_scope_stack(
        &registry,
        &ingestor.finish().scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("negative wall_loops must not wrap to u32::MAX");
    assert_eq!(
        error,
        ResolutionError::Application(ConfigResolutionError::OutOfRange {
            key: "wall_loops".to_owned(),
            value: -1.0,
            min: Some(0.0),
            max: None,
            index: None,
        })
    );
}

#[test]
fn unsigned_typed_counts_reject_negative_and_overflow_without_registry_bounds() {
    let registry = registry(BTreeMap::from([(
        "wall_loops".to_owned(),
        ConfigFieldEntry {
            field_type: "int".to_owned(),
            ..Default::default()
        },
    )]));
    for value in [-1, i64::from(u32::MAX) + 1] {
        let mut ingestor = ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                ConfigScope::Global,
                &HashMap::from([("wall_loops".into(), ConfigValue::Int(value))]),
            )
            .unwrap();
        let error = resolve_scope_stack(
            &registry,
            &ingestor.finish().scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("unsigned extraction must remain checked without schema bounds");
        assert_eq!(
            error,
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                key: "wall_loops".into(),
                value: value as f64,
                min: Some(0.0),
                max: Some(f64::from(u32::MAX)),
                index: None,
            })
        );
    }
    for value in [0, u32::MAX] {
        let mut ingestor = ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                ConfigScope::Global,
                &HashMap::from([("wall_loops".into(), ConfigValue::Int(i64::from(value)))]),
            )
            .unwrap();
        let resolved = resolve_scope_stack(
            &registry,
            &ingestor.finish().scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect("representable unsigned counts must remain accepted");
        assert_eq!(resolved.wall_loops, value);
    }
}

/// Canonical `coFloatOrPercent` bounds are *unit* bounds (canonical
/// `PrintConfigDef::init_fff_params`'s `max_literal` and the declaration's
/// `ratio_over`, e.g. `overhang_reverse_threshold`): the upper side constrains
/// the literal form only, because a percent magnitude's absolute equivalent is
/// only known after Phase-B `get_abs_value(base)`. Enforcing the literal max
/// against the raw magnitude rejected canonical's own default
/// `overhang_reverse_threshold = 50%` on a `[0, 10]` mm declaration and aborted
/// every real 3MF (wayfinder ticket 184).
#[test]
fn float_or_percent_literal_max_does_not_cap_a_percent_magnitude() {
    let registry = registry(BTreeMap::from([(
        "probe_overhang_threshold".to_owned(),
        ConfigFieldEntry {
            field_type: "float_or_percent".to_owned(),
            min: Some(0.0),
            max: Some(10.0),
            ..ConfigFieldEntry::default()
        },
    )]));

    for (label, authored) in [
        (
            "percent form",
            ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
        ),
        ("percent variant", ConfigValue::Percent(50.0)),
    ] {
        let mut ingestor = ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                ConfigScope::Global,
                &HashMap::from([("probe_overhang_threshold".into(), authored)]),
            )
            .unwrap();
        let resolved = resolve_scope_stack(
            &registry,
            &ingestor.finish().scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .unwrap_or_else(|error| {
            panic!("{label}: a percent magnitude is not capped by the literal max, got {error}")
        });
        assert_eq!(
            resolved.extensions.get("probe_overhang_threshold"),
            Some(&ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            }),
            "{label}: the authored magnitude must survive resolution"
        );
    }

    // The literal form keeps the cap: 50 mm exceeds the declared 10 mm.
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_delta(
            ConfigScope::Global,
            &HashMap::from([("probe_overhang_threshold".into(), ConfigValue::Float(50.0))]),
        )
        .unwrap();
    let error = resolve_scope_stack(
        &registry,
        &ingestor.finish().scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect_err("a literal value above the declared max must stay rejected");
    assert_eq!(
        error,
        ResolutionError::Application(ConfigResolutionError::OutOfRange {
            key: "probe_overhang_threshold".into(),
            value: 50.0,
            min: Some(0.0),
            max: Some(10.0),
            index: None,
        })
    );
}

/// Packet 55 (AC-15): `overhang_reverse_threshold` declares the canonical
/// `coFloatOrPercent` bounds (`min = 0`, literal `max = 20`, default `50%`) on
/// both perimeter manifests. A literal `25` is rejected by the declared max,
/// while `50%`, `100%` and `0` are accepted (ticket 184's percent-magnitude
/// exemption keeps percent forms outside the literal cap).
#[test]
fn overhang_reverse_threshold_bounds_reject_literal_25_and_accept_percent_magnitudes() {
    for (module, relative) in [
        (
            "classic-perimeters",
            "../../modules/core-modules/classic-perimeters/classic-perimeters.toml",
        ),
        (
            "arachne-perimeters",
            "../../modules/core-modules/arachne-perimeters/arachne-perimeters.toml",
        ),
    ] {
        let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
        let manifest: toml::Value = std::fs::read_to_string(manifest_path)
            .unwrap_or_else(|error| panic!("{module}: read manifest: {error}"))
            .parse()
            .unwrap_or_else(|error| panic!("{module}: parse manifest: {error}"));
        let field = &manifest["config"]["schema"]["overhang_reverse_threshold"];
        assert_eq!(field["type"].as_str(), Some("float_or_percent"), "{module}");
        assert_eq!(field["default"].as_str(), Some("50%"), "{module}");
        assert_eq!(field["min"].as_float(), Some(0.0), "{module}");
        assert_eq!(field["max"].as_float(), Some(20.0), "{module}");
        assert_eq!(field["unit"].as_str(), Some("mm"), "{module}");

        let entry = ConfigFieldEntry {
            field_type: field["type"].as_str().unwrap().to_owned(),
            default: field["default"].as_str().map(str::to_owned),
            min: field["min"].as_float(),
            max: field["max"].as_float(),
            ..ConfigFieldEntry::default()
        };
        let registry = registry(BTreeMap::from([(
            "overhang_reverse_threshold".to_owned(),
            entry,
        )]));

        // Literal 25 exceeds the declared 20 mm literal max -> rejected.
        let mut ingestor = ConfigIngestor::new(&registry);
        ingestor
            .ingest_delta(
                ConfigScope::Global,
                &HashMap::from([(
                    "overhang_reverse_threshold".into(),
                    ConfigValue::Float(25.0),
                )]),
            )
            .unwrap();
        let error = resolve_scope_stack(
            &registry,
            &ingestor.finish().scoped,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("a literal 25 must be rejected by the 20 mm max");
        assert!(
            matches!(
                error,
                ResolutionError::Application(ConfigResolutionError::OutOfRange { .. })
            ),
            "{module}: expected OutOfRange for literal 25, got {error:?}"
        );

        // 50%, 100% and 0 are accepted.
        for (label, authored) in [
            (
                "50%",
                ConfigValue::FloatOrPercent {
                    value: 50.0,
                    is_percent: true,
                },
            ),
            (
                "100%",
                ConfigValue::FloatOrPercent {
                    value: 100.0,
                    is_percent: true,
                },
            ),
            ("0", ConfigValue::Float(0.0)),
        ] {
            let mut ingestor = ConfigIngestor::new(&registry);
            ingestor
                .ingest_delta(
                    ConfigScope::Global,
                    &HashMap::from([("overhang_reverse_threshold".into(), authored)]),
                )
                .unwrap();
            let resolved = resolve_scope_stack(
                &registry,
                &ingestor.finish().scoped,
                &ResolutionTarget::default(),
                &expansion(),
            )
            .unwrap_or_else(|error| panic!("{module}: {label} must be accepted, got {error}"));
            assert!(
                resolved
                    .extensions
                    .contains_key("overhang_reverse_threshold"),
                "{module}: {label} must survive resolution"
            );
        }
    }
}

/// Packet 63 (AC-10): `gap_fill_target` over a registry built from the real
/// `infill-gap-fill` manifest declaration.
///
/// A scoped config that never states the key resolves the canonical default
/// `nowhere`; an `Object` statement of `everywhere` resolves for that object's
/// target only.
#[test]
fn gap_fill_target_resolves_default_and_object_scope() {
    let manifest_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../modules/core-modules/infill-gap-fill/infill-gap-fill.toml");
    let manifest: toml::Value = std::fs::read_to_string(manifest_path)
        .expect("read infill-gap-fill manifest")
        .parse()
        .expect("parse manifest");
    let field = &manifest["config"]["schema"]["gap_fill_target"];
    let entry = ConfigFieldEntry {
        field_type: field["type"].as_str().expect("type").to_owned(),
        default: field["default"].as_str().map(str::to_owned),
        values: Some(
            field["values"]
                .as_array()
                .expect("values")
                .iter()
                .map(|value| value.as_str().expect("value").to_owned())
                .collect(),
        ),
        denied_scopes: field["denied_scopes"]
            .as_array()
            .expect("denied_scopes")
            .iter()
            .map(|scope| scope.as_str().expect("scope").to_owned())
            .collect(),
        ..Default::default()
    };
    let registry = registry(BTreeMap::from([("gap_fill_target".to_owned(), entry)]));

    // Default: nothing states the key.
    let none = ConfigIngestor::new(&registry).finish().scoped;
    let resolved =
        resolve_scope_stack(&registry, &none, &ResolutionTarget::default(), &expansion())
            .expect("an unstated enum key resolves to its default");
    assert_eq!(
        resolved.to_config_map().get("gap_fill_target"),
        Some(&ConfigValue::String("nowhere".to_string())),
        "canonical default is gftNowhere"
    );

    // Object scope: object `obj` says everywhere; another object keeps nowhere.
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_delta(
            ConfigScope::Object("obj".to_owned()),
            &HashMap::from([(
                "gap_fill_target".to_owned(),
                ConfigValue::String("everywhere".to_owned()),
            )]),
        )
        .expect("enum value is in the declared domain");
    let scoped = ingestor.finish().scoped;
    let for_obj = resolve_scope_stack(
        &registry,
        &scoped,
        &ResolutionTarget {
            object_id: "obj".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("object scope resolves");
    assert_eq!(
        for_obj.to_config_map().get("gap_fill_target"),
        Some(&ConfigValue::String("everywhere".to_string()))
    );
    let for_other = resolve_scope_stack(
        &registry,
        &scoped,
        &ResolutionTarget {
            object_id: "other".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("another object resolves");
    assert_eq!(
        for_other.to_config_map().get("gap_fill_target"),
        Some(&ConfigValue::String("nowhere".to_string())),
        "the object statement must not leak to sibling objects"
    );
}
