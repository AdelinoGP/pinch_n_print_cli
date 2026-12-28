//! Independent literal-oracle tests for typed scope-stack resolution.

use std::collections::{BTreeMap, HashMap};

use slicer_config::{
    assemble_registry, query_z_grid, resolution::resolve_physical_extruder_map,
    resolve_scope_stack, resolve_tool_topology, ConfigIngestor, ConfigSchemaRegistry, ConfigScope,
    ExpansionContext, HostChannels, LayerConfigRange, ModuleDeclaration, ResolutionError,
    ResolutionTarget, ResolvedObjectLayerConfig, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigResolutionError, ConfigValue};

fn registry() -> ConfigSchemaRegistry {
    let schema = ConfigSchema {
        entries: BTreeMap::from([
            (
                "custom_extension".to_owned(),
                ConfigFieldEntry {
                    field_type: "string".to_owned(),
                    ..ConfigFieldEntry::default()
                },
            ),
            (
                "support_raft_layers".to_owned(),
                ConfigFieldEntry {
                    field_type: "int".to_owned(),
                    ..ConfigFieldEntry::default()
                },
            ),
        ]),
    };

    assemble_registry(
        &[ModuleDeclaration {
            module_id: "dev.pinch.test.scope-resolution".to_owned(),
            schema,
            ..ModuleDeclaration::default()
        }],
        &HostChannels::from_live(),
    )
    .expect("scope-resolution fixture registry must assemble")
    .registry
}

fn delta(entries: impl IntoIterator<Item = (&'static str, ConfigValue)>) -> ScopeDelta {
    ScopeDelta {
        values: entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

/// Ingest authored string entries through the tolerant ingestor and return the
/// typed scoped config. Ingestion does not range/enum-check host runtime keys,
/// so the nozzle-hardness validator (or the resolver's scope admission) is the
/// gate under test.
fn ingest_strings(registry: &ConfigSchemaRegistry, entries: &[(&str, &str)]) -> ScopedConfig {
    let mut ingestor = ConfigIngestor::tolerant(registry);
    let authored = entries
        .iter()
        .map(|(key, value)| ((*key).to_owned(), ConfigValue::String((*value).to_owned())))
        .collect();
    ingestor
        .ingest_flat(&authored)
        .expect("ingestion types the value; domain validation is explicit");
    ingestor.finish().scoped
}

#[test]
fn scope_stack_matches_hand_authored_precedence_table() {
    let registry = registry();
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                delta([("sparse_infill_density", ConfigValue::Float(0.10))]),
            ),
            (
                ConfigScope::Object("obj-a".to_owned()),
                delta([("sparse_infill_density", ConfigValue::Float(0.20))]),
            ),
            (
                ConfigScope::Modifier {
                    object_id: "obj-a".to_owned(),
                    modifier_id: "priority-10".to_owned(),
                },
                delta([("sparse_infill_density", ConfigValue::Float(0.30))]),
            ),
            (
                ConfigScope::Modifier {
                    object_id: "obj-a".to_owned(),
                    modifier_id: "priority-20".to_owned(),
                },
                delta([("sparse_infill_density", ConfigValue::Float(0.40))]),
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                delta([("sparse_infill_density", ConfigValue::Float(0.50))]),
            ),
            (
                ConfigScope::PaintSemantic("support_enforcer".to_owned()),
                delta([("sparse_infill_density", ConfigValue::Float(0.60))]),
            ),
            (
                ConfigScope::Tool(1),
                delta([("sparse_infill_density", ConfigValue::Float(0.70))]),
            ),
        ]),
        ..ScopedConfig::default()
    };

    let rows = [
        (
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                modifier_ids: vec!["priority-10".to_owned(), "priority-20".to_owned()],
                paint_semantics: vec!["support_enforcer".to_owned(), "material".to_owned()],
                tool_index: Some(1),
                ..ResolutionTarget::default()
            },
            0.70_f32,
        ),
        (
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                modifier_ids: vec!["priority-10".to_owned(), "priority-20".to_owned()],
                paint_semantics: vec!["support_enforcer".to_owned(), "material".to_owned()],
                tool_index: None,
                ..ResolutionTarget::default()
            },
            0.60_f32,
        ),
        (
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                modifier_ids: vec!["priority-10".to_owned(), "priority-20".to_owned()],
                paint_semantics: vec!["material".to_owned()],
                tool_index: None,
                ..ResolutionTarget::default()
            },
            0.50_f32,
        ),
        (
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                modifier_ids: vec!["priority-10".to_owned(), "priority-20".to_owned()],
                ..ResolutionTarget::default()
            },
            0.40_f32,
        ),
        (
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                modifier_ids: vec!["priority-10".to_owned()],
                ..ResolutionTarget::default()
            },
            0.30_f32,
        ),
        (
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                ..ResolutionTarget::default()
            },
            0.20_f32,
        ),
        (
            ResolutionTarget {
                object_id: "obj-b".to_owned(),
                ..ResolutionTarget::default()
            },
            0.10_f32,
        ),
    ];

    for (target, expected_density) in rows {
        let resolved = resolve_scope_stack(&registry, &scoped, &target, &expansion())
            .expect("literal precedence row must resolve");
        assert_eq!(resolved.sparse_infill_density, expected_density);
        assert_eq!(
            resolved.line_width, 0.45_f64,
            "Phase-B expansion must run after the complete scope merge"
        );
    }
}

#[test]
fn explicit_default_is_a_real_override() {
    let registry = registry();
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                delta([
                    ("wall_loops", ConfigValue::Int(3)),
                    ("custom_extension", ConfigValue::String("global".to_owned())),
                ]),
            ),
            (
                ConfigScope::Object("obj-a".to_owned()),
                delta([
                    ("wall_loops", ConfigValue::Int(2)),
                    ("custom_extension", ConfigValue::String("object".to_owned())),
                ]),
            ),
        ]),
        ..ScopedConfig::default()
    };

    let resolved = resolve_scope_stack(
        &registry,
        &scoped,
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("an explicitly authored default is a valid override");

    assert_eq!(resolved.wall_loops, 2);
    assert_eq!(
        resolved.extensions.get("custom_extension"),
        Some(&ConfigValue::String("object".to_owned()))
    );

    let paint_scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                delta([("custom_extension", ConfigValue::String("global".to_owned()))]),
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                delta([("custom_extension", ConfigValue::String(String::new()))]),
            ),
        ]),
        ..ScopedConfig::default()
    };

    let paint_resolved = resolve_scope_stack(
        &registry,
        &paint_scoped,
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            paint_semantics: vec!["material".to_owned()],
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("a paint-scoped extension set to its default must be retained");

    assert_eq!(
        paint_resolved.extensions.get("custom_extension"),
        Some(&ConfigValue::String(String::new()))
    );
}

#[test]
fn z_grid_query_returns_hand_computed_object_record() {
    let registry = registry();
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                delta([
                    ("layer_height", ConfigValue::Float(0.20)),
                    ("initial_layer_print_height", ConfigValue::Float(0.30)),
                ]),
            ),
            (
                ConfigScope::Object("obj-a".to_owned()),
                delta([
                    ("layer_height", ConfigValue::Float(0.25)),
                    ("support_raft_layers", ConfigValue::Int(2)),
                ]),
            ),
        ]),
        ..ScopedConfig::default()
    };

    let actual = query_z_grid(
        &registry,
        &scoped,
        &BTreeMap::from([("obj-a".to_owned(), 2.0)]),
        &expansion(),
    )
    .expect("valid object planning values must resolve");

    assert_eq!(
        actual,
        vec![
            // exhaustive: every field in the exact public Z-grid record is asserted.
            ResolvedObjectLayerConfig {
                object_id: "obj-a".to_owned(),
                object_height: 2.0,
                layer_height: 0.25,
                first_layer_height: 0.30,
                support_raft_layers: 2,
                // Canonical `generate_object_layers` keeps a layer while its
                // midpoint is below the object height, so the 2.05 top stays:
                // its midpoint is 1.925 < 2.0. A top-based walk would stop at
                // 1.80.
                layer_z_tops: vec![0.30, 0.55, 0.80, 1.05, 1.30, 1.55, 1.80, 2.05],
            }
        ]
    );
}

#[test]
fn invalid_object_height_is_rejected_atomically() {
    let registry = registry();
    let error = query_z_grid(
        &registry,
        &ScopedConfig::default(),
        &BTreeMap::from([("obj-a".to_owned(), 2.0), ("obj-b".to_owned(), -0.5)]),
        &expansion(),
    )
    .expect_err("one invalid height must reject the atomic query");

    assert_eq!(
        error,
        ResolutionError::InvalidObjectHeight {
            object_id: "obj-b".to_owned(),
            value: Some(-0.5),
        }
    );
}

#[test]
fn invalid_support_raft_layer_counts_are_rejected_instead_of_wrapped() {
    let registry = registry();

    for invalid_count in [-1_i64, 4_294_967_296_i64] {
        let scoped = ScopedConfig {
            deltas: BTreeMap::from([(
                ConfigScope::Object("obj-a".to_owned()),
                delta([("support_raft_layers", ConfigValue::Int(invalid_count))]),
            )]),
            ..ScopedConfig::default()
        };

        let error = query_z_grid(
            &registry,
            &scoped,
            &BTreeMap::from([("obj-a".to_owned(), 2.0)]),
            &expansion(),
        )
        .expect_err("an invalid raft count must not be cast into a u32");

        assert!(matches!(
            error,
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                key,
                value,
                min: Some(0.0),
                max: Some(4_294_967_295.0),
                index: None,
            }) if key == "support_raft_layers" && value == invalid_count as f64
        ));
    }
}

// ADR-0075 two-tier extruder/tool scope model.

/// Merge two authored deltas into one scope entry.
fn merged(first: ScopeDelta, second: ScopeDelta) -> ScopeDelta {
    ScopeDelta {
        values: first.values.into_iter().chain(second.values).collect(),
    }
}

fn density(value: f64) -> ScopeDelta {
    delta([("sparse_infill_density", ConfigValue::Float(value))])
}

/// Canonical Orca `coInts`: a 1-based tool -> extruder map authored globally.
fn filament_map_delta(entries: &[i64]) -> ScopeDelta {
    delta([(
        "filament_map",
        ConfigValue::List(entries.iter().copied().map(ConfigValue::Int).collect()),
    )])
}

/// The canonical OrcaSlicer wire shape: a `coInts`/`coFloats` array of strings.
fn string_vector(entries: &[&str]) -> ConfigValue {
    ConfigValue::List(
        entries
            .iter()
            .map(|entry| ConfigValue::String((*entry).to_owned()))
            .collect(),
    )
}

fn density_at(
    registry: &ConfigSchemaRegistry,
    scoped: &ScopedConfig,
    target: &ResolutionTarget,
) -> f32 {
    resolve_scope_stack(registry, scoped, target, &expansion())
        .expect("every authored scope in this fixture is admissible")
        .sparse_infill_density
}

/// The `material` paint semantic plus tool 1: the two scopes that surround the
/// extruder tier, so an `Extruder(e)` delta can only win between them.
fn paint_and_tool_one() -> ResolutionTarget {
    ResolutionTarget {
        object_id: "obj-a".to_owned(),
        paint_semantics: vec!["material".to_owned()],
        tool_index: Some(1),
        ..ResolutionTarget::default()
    }
}

/// AC-1: `ConfigScope::Extruder(u32)` composes in exactly the ADR-0075 order
/// `Global < Object < LayerRange < Modifier < PaintSemantic < Extruder(e) <
/// Tool(f)`, with `e` selected through the resolved `filament_map`.
#[test]
fn extruder_and_tool_precedence_matches_the_two_tier_chain() {
    let registry = registry();

    // The scope chain is also the enum's `Ord`: a stack walker that sorts scope
    // variants can never disagree with the resolver.
    assert!(ConfigScope::Object("obj-a".to_owned()) < ConfigScope::PaintSemantic("m".to_owned()));
    assert!(ConfigScope::PaintSemantic("m".to_owned()) < ConfigScope::Extruder(0));
    assert!(ConfigScope::Extruder(u32::MAX) < ConfigScope::Tool(0));

    let layered = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                merged(density(0.10), filament_map_delta(&[1, 2])),
            ),
            (ConfigScope::Object("obj-a".to_owned()), density(0.20)),
            (
                ConfigScope::Modifier {
                    object_id: "obj-a".to_owned(),
                    modifier_id: "mod-1".to_owned(),
                },
                density(0.40),
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                density(0.50),
            ),
            (ConfigScope::Extruder(1), density(0.60)),
            (ConfigScope::Tool(1), density(0.70)),
        ]),
        layer_ranges: BTreeMap::from([(
            "obj-a".to_owned(),
            vec![
                LayerConfigRange::new("obj-a".to_owned(), 0, 0.0, 0.2, density(0.30))
                    .expect("the layer range covers [0.0, 0.2)"),
            ],
        )]),
        ..ScopedConfig::default()
    };

    // AC-1 pins every dimension, including that `extruder_index` is derived.
    // exhaustive: the full target row of the precedence chain.
    let full = ResolutionTarget {
        object_id: "obj-a".to_owned(),
        modifier_ids: vec!["mod-1".to_owned()],
        paint_semantics: vec!["material".to_owned()],
        tool_index: Some(1),
        extruder_index: None,
        layer_top_z: Some(0.1),
    };

    // Peel the chain from the top: each removal exposes exactly the next scope
    // down, so a value can only come from the scope whose turn it is.
    assert_eq!(
        density_at(&registry, &layered, &full),
        0.70,
        "Tool(1) is the top of the chain"
    );

    let without_tool = ScopedConfig {
        deltas: layered
            .deltas
            .iter()
            .filter(|(scope, _)| **scope != ConfigScope::Tool(1))
            .map(|(scope, delta)| (scope.clone(), delta.clone()))
            .collect(),
        ..layered.clone()
    };
    assert_eq!(
        density_at(&registry, &without_tool, &full),
        0.60,
        "Extruder(1) outranks PaintSemantic and is selected by filament_map(tool 1) = 2"
    );

    let without_extruder = ScopedConfig {
        deltas: without_tool
            .deltas
            .iter()
            .filter(|(scope, _)| **scope != ConfigScope::Extruder(1))
            .map(|(scope, delta)| (scope.clone(), delta.clone()))
            .collect(),
        ..without_tool.clone()
    };
    assert_eq!(
        density_at(&registry, &without_extruder, &full),
        0.50,
        "PaintSemantic is the next scope down"
    );

    let no_paint = ResolutionTarget {
        paint_semantics: Vec::new(),
        ..full.clone()
    };
    assert_eq!(density_at(&registry, &without_extruder, &no_paint), 0.40);

    let no_modifier = ResolutionTarget {
        modifier_ids: Vec::new(),
        ..no_paint.clone()
    };
    assert_eq!(density_at(&registry, &without_extruder, &no_modifier), 0.30);

    let no_layer = ResolutionTarget {
        layer_top_z: None,
        ..no_modifier.clone()
    };
    assert_eq!(density_at(&registry, &without_extruder, &no_layer), 0.20);

    let other_object = ResolutionTarget {
        object_id: "obj-b".to_owned(),
        ..no_layer.clone()
    };
    assert_eq!(
        density_at(&registry, &without_extruder, &other_object),
        0.10
    );

    // An explicit extruder index is authoritative and needs no tool.
    let extruder_only = ResolutionTarget {
        tool_index: None,
        extruder_index: Some(1),
        ..no_paint.clone()
    };
    assert_eq!(density_at(&registry, &without_tool, &extruder_only), 0.60);

    // The map -- not the tool ordinal -- picks the extruder: pointing both
    // tools at extruder 1 leaves tool 1 with no Extruder(1) statement to apply.
    let both_tools_on_extruder_one = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                merged(density(0.10), filament_map_delta(&[1, 1])),
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                density(0.50),
            ),
            (ConfigScope::Extruder(1), density(0.60)),
        ]),
        ..ScopedConfig::default()
    };
    assert_eq!(
        density_at(
            &registry,
            &both_tools_on_extruder_one,
            &paint_and_tool_one()
        ),
        0.50,
        "filament_map(tool 1) = 1 resolves extruder 0, which states nothing"
    );

    // Extruder(0) is reachable the same way.
    let extruder_zero = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                merged(density(0.10), filament_map_delta(&[1, 1])),
            ),
            (
                ConfigScope::PaintSemantic("material".to_owned()),
                density(0.50),
            ),
            (ConfigScope::Extruder(0), density(0.55)),
        ]),
        ..ScopedConfig::default()
    };
    assert_eq!(
        density_at(&registry, &extruder_zero, &paint_and_tool_one()),
        0.55
    );
}

/// Build the topology fixture: an optional authored `filament_map`, plus the
/// authored vector lengths that supply the unattributed counts.
fn topology_fixture(
    filament_map: Option<&[i64]>,
    observed_tool_vector_len: usize,
    observed_extruder_vector_len: usize,
) -> ScopedConfig {
    let mut scoped = ScopedConfig {
        observed_tool_vector_len,
        observed_extruder_vector_len,
        ..ScopedConfig::default()
    };
    if let Some(entries) = filament_map {
        scoped
            .deltas
            .insert(ConfigScope::Global, filament_map_delta(entries));
    }
    scoped
}

/// AC-3: an authored 1-based Orca `int-list` becomes a zero-based map.
#[test]
fn filament_map_one_based_entries_become_zero_based_extruders() {
    // `filament_map = ["1", "1", "2"]` -- two filaments on extruder 0, one on
    // extruder 1. The extruder count comes from the authored per-extruder
    // vector (`nozzle_diameter = ["0.4", "0.6"]`), never from the map itself.
    let scoped = topology_fixture(Some(&[1, 1, 2]), 3, 2);
    let topology =
        resolve_tool_topology(&scoped, &[]).expect("every map entry names a declared extruder");

    assert_eq!(topology.tool_count, 3);
    assert_eq!(topology.extruder_count, 2);
    assert_eq!(topology.filament_map, vec![0, 0, 1]);
    assert_eq!(topology.extruder_for_tool(0), Some(0));
    assert_eq!(topology.extruder_for_tool(1), Some(0));
    assert_eq!(topology.extruder_for_tool(2), Some(1));
}

/// AC-3 on the real wire: canonical OrcaSlicer writes `filament_map` as JSON
/// strings (`["1", "1", "2"]`). Ingestion coerces an `int-list` declaration's
/// entries to `Int`, so resolution reads integers and the authored 1-based map
/// still lands as a zero-based one.
#[test]
fn filament_map_ingests_orca_string_entries_into_zero_based_extruders() {
    let registry = registry();
    let mut ingestor = ConfigIngestor::tolerant(&registry);
    ingestor
        .ingest_flat(&HashMap::from([
            ("filament_map".to_owned(), string_vector(&["1", "1", "2"])),
            // The extruder count comes only from authored evidence.
            ("nozzle_diameter".to_owned(), string_vector(&["0.4", "0.6"])),
        ]))
        .expect("Orca string entries are a typed authoring of an int-list key");
    let outcome = ingestor.finish();

    assert_eq!(
        outcome
            .scoped
            .global()
            .and_then(|delta| delta.values.get("filament_map")),
        Some(&ConfigValue::List(vec![
            ConfigValue::Int(1),
            ConfigValue::Int(1),
            ConfigValue::Int(2),
        ])),
        "`int-list` ingestion coerces Orca's string entries to integers"
    );

    let topology =
        resolve_tool_topology(&outcome.scoped, &[]).expect("every entry names a declared extruder");
    assert_eq!(
        topology.tool_count, 3,
        "the authored map length is tool-count evidence"
    );
    assert_eq!(topology.extruder_count, 2);
    assert_eq!(topology.filament_map, vec![0, 0, 1]);
    assert_eq!(topology.extruder_for_tool(2), Some(1));
}

/// AC-3: an unauthored map degenerates to extruder 0 on a single-nozzle print.
#[test]
fn filament_map_unauthored_single_extruder_maps_every_tool_to_zero() {
    let scoped = topology_fixture(None, 3, 0);
    let topology = resolve_tool_topology(&scoped, &[]).expect("one extruder can host any tool");

    assert_eq!(topology.tool_count, 3);
    assert_eq!(topology.extruder_count, 1);
    for tool_index in 0..topology.tool_count {
        assert_eq!(
            topology.extruder_for_tool(tool_index),
            Some(0),
            "tool {tool_index} must print on the only extruder"
        );
    }
    // A tool index the model references but no config key also counts.
    let referenced = resolve_tool_topology(&scoped, &[4]).expect("one extruder hosts any tool");
    assert_eq!(referenced.tool_count, 5);
    assert_eq!(referenced.extruder_for_tool(4), Some(0));
}

/// AC-3: an unauthored map is 1:1 when the print has enough extruders.
#[test]
fn filament_map_unauthored_multi_extruder_maps_tool_to_its_own_extruder() {
    let scoped = topology_fixture(None, 2, 2);
    let topology =
        resolve_tool_topology(&scoped, &[]).expect("2 tools fit on 2 extruders without a map");

    assert_eq!(topology.filament_map, vec![0, 1]);
    assert_eq!(topology.extruder_for_tool(1), Some(1));
}

/// AC-3: a map shorter than the tool count falls back to extruder 0 on a
/// single-nozzle print, matching canonical `Print::get_extruder_id`.
#[test]
fn filament_map_shorter_than_tool_count_falls_back_to_extruder_zero() {
    let scoped = topology_fixture(Some(&[1]), 3, 0);
    let topology = resolve_tool_topology(&scoped, &[]).expect("one extruder hosts every tool");

    assert_eq!(topology.extruder_count, 1);
    assert_eq!(topology.extruder_for_tool(0), Some(0));
    assert_eq!(topology.extruder_for_tool(2), Some(0));
}

/// AC-N4: an out-of-bounds entry, an unmappable multi-extruder print, and a
/// `filament_map` that is not an integer list all fail fatally -- never a silent
/// fallback to the unauthored mapping.
#[test]
fn invalid_filament_map_is_fatal() {
    // The map is 1-based: `0` names no extruder at all.
    assert_eq!(
        resolve_tool_topology(&topology_fixture(Some(&[0, 1]), 2, 2), &[]),
        Err(ResolutionError::InvalidFilamentMap {
            index: 0,
            value: 0,
            extruder_count: 2,
        })
    );
    // ... and `3` names an extruder the print does not have.
    assert_eq!(
        resolve_tool_topology(&topology_fixture(Some(&[1, 3]), 2, 2), &[]),
        Err(ResolutionError::InvalidFilamentMap {
            index: 1,
            value: 3,
            extruder_count: 2,
        })
    );

    // Three tools cannot share two extruders without a map.
    assert_eq!(
        resolve_tool_topology(&topology_fixture(None, 3, 2), &[]),
        Err(ResolutionError::UnmappedMultiExtruderTools {
            tool_count: 3,
            extruder_count: 2,
        })
    );
    // An authored map that stops short of the tool count is equally unmappable.
    assert_eq!(
        resolve_tool_topology(&topology_fixture(Some(&[1, 2]), 3, 2), &[]),
        Err(ResolutionError::UnmappedMultiExtruderTools {
            tool_count: 3,
            extruder_count: 2,
        })
    );

    // A value ingest could not type as an integer list is a defect, not an
    // "unauthored" map (packet step-1 open question, recorded in Deviations).
    let mut untyped = topology_fixture(None, 1, 1);
    untyped.deltas.insert(
        ConfigScope::Global,
        delta([("filament_map", ConfigValue::String("1,1".to_owned()))]),
    );
    assert!(matches!(
        resolve_tool_topology(&untyped, &[]),
        Err(ResolutionError::Application(
            ConfigResolutionError::TypeMismatch { key, .. }
        )) if key == "filament_map"
    ));

    // The same fatality reaches the production resolver through the derived
    // extruder index, so a slice cannot post-process an invalid map.
    let registry = registry();
    let scoped = ScopedConfig {
        deltas: BTreeMap::from([
            (ConfigScope::Global, filament_map_delta(&[0])),
            (ConfigScope::Extruder(1), density(0.60)),
        ]),
        ..ScopedConfig::default()
    };
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                object_id: "obj-a".to_owned(),
                tool_index: Some(0),
                ..ResolutionTarget::default()
            },
            &expansion(),
        ),
        Err(ResolutionError::InvalidFilamentMap {
            index: 0,
            value: 0,
            extruder_count: 2,
        })
    );
}

/// AC-N1 (packet 68): malformed `extruder_offset` values in Global or
/// Extruder(e) deltas are fatal, naming the scope and raw value; object-scoped
/// statements are denied; valid `"XxY"` values resolve into the extension.
#[test]
fn invalid_extruder_offset_is_fatal() {
    let registry = registry();

    for malformed in ["18", "18x0x5", "NaNx0", "axb"] {
        let global = ScopedConfig {
            deltas: BTreeMap::from([(
                ConfigScope::Global,
                delta([("extruder_offset", ConfigValue::String(malformed.to_owned()))]),
            )]),
            ..ScopedConfig::default()
        };
        let error = resolve_scope_stack(
            &registry,
            &global,
            &ResolutionTarget::default(),
            &expansion(),
        )
        .expect_err("malformed global extruder_offset must be fatal");
        assert_eq!(
            error,
            ResolutionError::InvalidExtruderOffset {
                scope: ConfigScope::Global,
                value: malformed.to_owned(),
            }
        );
        let message = error.to_string();
        assert!(
            message.contains("global") && message.contains(malformed),
            "the error must name the scope and raw value, got: {message}"
        );

        let extruder = ScopedConfig {
            deltas: BTreeMap::from([(
                ConfigScope::Extruder(1),
                delta([("extruder_offset", ConfigValue::String(malformed.to_owned()))]),
            )]),
            ..ScopedConfig::default()
        };
        let error = resolve_scope_stack(
            &registry,
            &extruder,
            &ResolutionTarget {
                extruder_index: Some(1),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("malformed extruder-scoped extruder_offset must be fatal");
        assert_eq!(
            error,
            ResolutionError::InvalidExtruderOffset {
                scope: ConfigScope::Extruder(1),
                value: malformed.to_owned(),
            }
        );
        let message = error.to_string();
        assert!(
            message.contains("extruder") && message.contains(malformed),
            "the error must name the scope and raw value, got: {message}"
        );
    }

    let object = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Object("obj1".to_owned()),
            delta([("extruder_offset", ConfigValue::String("1x0".to_owned()))]),
        )]),
        ..ScopedConfig::default()
    };
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &object,
            &ResolutionTarget {
                object_id: "obj1".to_owned(),
                ..ResolutionTarget::default()
            },
            &expansion(),
        ),
        Err(ResolutionError::ScopeDenied {
            key: "extruder_offset".to_owned(),
            scope: ConfigScope::Object("obj1".to_owned()),
        })
    );

    let valid = ScopedConfig {
        deltas: BTreeMap::from([
            (
                ConfigScope::Global,
                delta([("extruder_offset", ConfigValue::String("0x0".to_owned()))]),
            ),
            (
                ConfigScope::Extruder(1),
                delta([(
                    "extruder_offset",
                    ConfigValue::String("-2.5x1.25".to_owned()),
                )]),
            ),
        ]),
        ..ScopedConfig::default()
    };
    let resolved = resolve_scope_stack(
        &registry,
        &valid,
        &ResolutionTarget {
            extruder_index: Some(1),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("valid explicit scoped extruder_offset must resolve");
    assert_eq!(
        resolved.extensions.get("extruder_offset"),
        Some(&ConfigValue::String("-2.5x1.25".to_owned()))
    );
}

/// AC-N2 (packet 68): negative, non-integer, and non-list
/// `physical_extruder_map` values fail fatally; a scoped statement is denied.
#[test]
fn invalid_physical_extruder_map_is_fatal() {
    let registry = registry();

    let negative = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            delta([(
                "physical_extruder_map",
                ConfigValue::List(vec![ConfigValue::Int(-1), ConfigValue::Int(0)]),
            )]),
        )]),
        ..ScopedConfig::default()
    };
    let error = resolve_physical_extruder_map(&negative)
        .expect_err("negative physical_extruder_map entry must be fatal");
    assert_eq!(
        error,
        ResolutionError::InvalidPhysicalExtruderMap {
            index: 0,
            value: -1,
        }
    );
    assert!(
        error.to_string().contains("physical_extruder_map") && error.to_string().contains("-1"),
        "the error must name the key and offending value, got: {error}"
    );

    let non_integer_string = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            delta([(
                "physical_extruder_map",
                ConfigValue::List(vec![ConfigValue::String("abc".to_owned())]),
            )]),
        )]),
        ..ScopedConfig::default()
    };
    assert!(matches!(
        resolve_physical_extruder_map(&non_integer_string),
        Err(ResolutionError::InvalidPhysicalExtruderMap { index: 0, .. })
    ));

    let non_list = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            delta([(
                "physical_extruder_map",
                ConfigValue::String("1,0".to_owned()),
            )]),
        )]),
        ..ScopedConfig::default()
    };
    assert!(matches!(
        resolve_physical_extruder_map(&non_list),
        Err(ResolutionError::InvalidPhysicalExtruderMap { index: 0, .. })
    ));

    let scoped = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Extruder(0),
            delta([(
                "physical_extruder_map",
                ConfigValue::List(vec![ConfigValue::Int(0)]),
            )]),
        )]),
        ..ScopedConfig::default()
    };
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                extruder_index: Some(0),
                ..ResolutionTarget::default()
            },
            &expansion(),
        ),
        Err(ResolutionError::ScopeDenied {
            key: "physical_extruder_map".to_owned(),
            scope: ConfigScope::Extruder(0),
        })
    );

    let valid = ScopedConfig {
        deltas: BTreeMap::from([(
            ConfigScope::Global,
            delta([("physical_extruder_map", string_vector(&["1", "0"]))]),
        )]),
        ..ScopedConfig::default()
    };
    assert_eq!(
        resolve_physical_extruder_map(&valid),
        Ok(vec![1, 0]),
        "numeric string entries are accepted, matching the canonical coInts wire"
    );
    assert_eq!(
        resolve_physical_extruder_map(&ScopedConfig::default()),
        Ok(Vec::new()),
        "an unauthored map is the empty identity"
    );
}

/// AC-N1 (packet 69): out-of-range `nozzle_hrc` / `required_nozzle_HRC` fail
/// fatally with `InvalidNozzleHrc`; the whole-print-only `nozzle_hrc` cannot
/// be stated per extruder and `required_nozzle_HRC` cannot be stated per
/// object.
#[test]
fn invalid_nozzle_hrc_is_fatal() {
    use slicer_config::resolution::validate_nozzle_hrc_keys;

    let registry = registry();
    for (wire_key, key, scope) in [
        ("nozzle_hrc", "nozzle_hrc", ConfigScope::Global),
        (
            "tool_config:1:required_nozzle_HRC",
            "required_nozzle_HRC",
            ConfigScope::Tool(1),
        ),
    ] {
        for value in ["-1", "501"] {
            let scoped = ingest_strings(&registry, &[(wire_key, value)]);
            assert_eq!(
                validate_nozzle_hrc_keys(&scoped),
                Err(ResolutionError::InvalidNozzleHrc {
                    key: key.to_owned(),
                    scope: scope.clone(),
                    value: value.parse::<i64>().expect("literal integer"),
                }),
                "{wire_key} = {value} must fail as InvalidNozzleHrc"
            );
        }
    }

    // Boundary values are accepted.
    for value in ["0", "500"] {
        let scoped = ingest_strings(
            &registry,
            &[("nozzle_hrc", value), ("required_nozzle_HRC", value)],
        );
        assert_eq!(validate_nozzle_hrc_keys(&scoped), Ok(()));
    }

    let scoped = ingest_strings(&registry, &[("extruder_config:0:nozzle_hrc", "50")]);
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                extruder_index: Some(0),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("nozzle_hrc is whole-print-only"),
        ResolutionError::ScopeDenied {
            key: "nozzle_hrc".to_owned(),
            scope: ConfigScope::Extruder(0),
        }
    );

    let scoped = ingest_strings(
        &registry,
        &[("object_config:obj1:required_nozzle_HRC", "50")],
    );
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                object_id: "obj1".to_owned(),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("required_nozzle_HRC cannot be stated per object"),
        ResolutionError::ScopeDenied {
            key: "required_nozzle_HRC".to_owned(),
            scope: ConfigScope::Object("obj1".to_owned()),
        }
    );
}

/// AC-N2 (packet 69): an unknown `nozzle_type` fails fatally with
/// `InvalidNozzleType`; `object_config` cannot state `nozzle_type`.
#[test]
fn invalid_nozzle_type_is_fatal() {
    use slicer_config::resolution::validate_nozzle_hrc_keys;

    let registry = registry();
    for (wire_key, scope) in [
        ("nozzle_type", ConfigScope::Global),
        ("extruder_config:1:nozzle_type", ConfigScope::Extruder(1)),
    ] {
        for value in ["titanium", "E3D"] {
            let scoped = ingest_strings(&registry, &[(wire_key, value)]);
            assert_eq!(
                validate_nozzle_hrc_keys(&scoped),
                Err(ResolutionError::InvalidNozzleType {
                    scope: scope.clone(),
                    value: value.to_owned(),
                }),
                "{wire_key} = {value} must fail as InvalidNozzleType"
            );
        }
    }

    // Every registered canonical value is accepted.
    for value in [
        "undefine",
        "hardened_steel",
        "stainless_steel",
        "tungsten_carbide",
        "brass",
    ] {
        let scoped = ingest_strings(&registry, &[("nozzle_type", value)]);
        assert_eq!(
            validate_nozzle_hrc_keys(&scoped),
            Ok(()),
            "registered nozzle_type {value:?} must be accepted"
        );
    }

    let scoped = ingest_strings(&registry, &[("object_config:obj1:nozzle_type", "brass")]);
    assert_eq!(
        resolve_scope_stack(
            &registry,
            &scoped,
            &ResolutionTarget {
                object_id: "obj1".to_owned(),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("nozzle_type cannot be stated per object"),
        ResolutionError::ScopeDenied {
            key: "nozzle_type".to_owned(),
            scope: ConfigScope::Object("obj1".to_owned()),
        }
    );
}
