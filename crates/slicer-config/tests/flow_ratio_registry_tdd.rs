//! Packet `orca-feature-gaps_33`: registry/scope behaviour of the flow-ratio
//! host runtime keys (ADR-0075 array explosion, bounds, defaults).

use std::collections::HashMap;

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ExpansionContext, HostChannels,
    ResolutionError, ResolutionTarget,
};
use slicer_ir::resolved_config::{
    DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL, HOST_RUNTIME_KEYS,
};
use slicer_ir::{ConfigResolutionError, ConfigValue};

fn live_registry() -> slicer_config::ConfigSchemaRegistry {
    assemble_registry(&[], &HostChannels::from_live())
        .expect("static host channels must assemble")
        .registry
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

fn resolve_source(
    registry: &slicer_config::ConfigSchemaRegistry,
    source: HashMap<String, ConfigValue>,
    target: &ResolutionTarget,
) -> Result<slicer_ir::ResolvedConfig, ResolutionError> {
    let mut ingestor = ConfigIngestor::tolerant(registry);
    ingestor
        .ingest_flat(&source)
        .expect("fixture source must ingest");
    let scoped = ingestor.finish().scoped;
    resolve_scope_stack(registry, &scoped, target, &expansion())
}

/// AC-2: the canonical coFloats array (`["1.0", "0.8"]`) explodes across the
/// tool axis; an explicit `tool_config:1:` statement outranks the array.
#[test]
fn filament_flow_ratio_array_explodes_per_tool_and_explicit_override_wins() {
    let registry = live_registry();
    let array = HashMap::from([(
        "filament_flow_ratio".to_owned(),
        ConfigValue::List(vec![
            ConfigValue::String("1.0".to_owned()),
            ConfigValue::String("0.8".to_owned()),
        ]),
    )]);
    let resolved_default = resolve_source(&registry, array.clone(), &ResolutionTarget::default())
        .expect("array element 0 must resolve as the global default");
    assert_eq!(
        resolved_default.extensions.get("filament_flow_ratio"),
        Some(&ConfigValue::Float(1.0)),
        "tool 0 inherits array element 0"
    );
    let resolved_tool_1 = resolve_source(
        &registry,
        array.clone(),
        &ResolutionTarget {
            tool_index: Some(1),
            ..Default::default()
        },
    )
    .expect("array element 1 must resolve on tool 1");
    assert_eq!(
        resolved_tool_1.extensions.get("filament_flow_ratio"),
        Some(&ConfigValue::Float(0.8)),
        "tool 1 receives exploded array element 1"
    );

    let explicit = HashMap::from([
        (
            "filament_flow_ratio".to_owned(),
            ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(0.8)]),
        ),
        (
            "tool_config:1:filament_flow_ratio".to_owned(),
            ConfigValue::Float(0.9),
        ),
    ]);
    let resolved_explicit = resolve_source(
        &registry,
        explicit,
        &ResolutionTarget {
            tool_index: Some(1),
            ..Default::default()
        },
    )
    .expect("explicit tool_config override must resolve");
    assert_eq!(
        resolved_explicit.extensions.get("filament_flow_ratio"),
        Some(&ConfigValue::Float(0.9)),
        "explicit tool_config:1 beats the exploded array element"
    );
}

/// AC-1/AC-2 host runtime defaults are seeded into `extensions` at resolution
/// time, including the canonical ten-pair SAFC model string and
/// `filament_flow_ratio`'s per-tool vector axis.
#[test]
fn flow_ratio_defaults_resolve_with_canonical_values_and_vector_scope() {
    let registry = live_registry();
    let resolved = resolve_source(&registry, HashMap::new(), &ResolutionTarget::default())
        .expect("empty source must resolve host defaults");
    assert_eq!(
        resolved.extensions.get("print_flow_ratio"),
        Some(&ConfigValue::Float(1.0))
    );
    assert_eq!(
        resolved.extensions.get("set_other_flow_ratios"),
        Some(&ConfigValue::Bool(false))
    );
    assert_eq!(
        resolved
            .extensions
            .get("small_area_infill_flow_compensation"),
        Some(&ConfigValue::Bool(false))
    );
    assert_eq!(
        resolved
            .extensions
            .get("small_area_infill_flow_compensation_model"),
        Some(&ConfigValue::String(
            DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL.to_owned()
        ))
    );
    let row = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == "filament_flow_ratio")
        .expect("filament_flow_ratio row");
    assert_eq!(row.vector_scope, slicer_ir::VectorScope::Tool);
    assert_eq!(row.scope, "filament");
}

/// AC-N1: bounds enforced at resolution name the key for every ratio key
/// (including `print_flow_ratio`'s tighter 0.01 lower bound).
#[test]
fn ratio_bounds_are_enforced_at_resolution_naming_the_key() {
    let registry = live_registry();
    let ratio_keys = [
        "print_flow_ratio",
        "filament_flow_ratio",
        "top_solid_infill_flow_ratio",
        "bottom_solid_infill_flow_ratio",
        "brim_flow_ratio",
        "outer_wall_flow_ratio",
        "inner_wall_flow_ratio",
        "overhang_flow_ratio",
        "sparse_infill_flow_ratio",
        "internal_solid_infill_flow_ratio",
        "gap_fill_flow_ratio",
        "support_flow_ratio",
        "support_interface_flow_ratio",
        "first_layer_flow_ratio",
    ];
    for key in ratio_keys {
        for bad in [-0.1_f64, 2.1] {
            let source = HashMap::from([(key.to_owned(), ConfigValue::Float(bad))]);
            match resolve_source(&registry, source, &ResolutionTarget::default()) {
                Err(ResolutionError::Application(ConfigResolutionError::OutOfRange {
                    key: error_key,
                    ..
                })) => assert_eq!(error_key, key, "out-of-range error must name {key}"),
                other => panic!("expected OutOfRange for {key}={bad}, got {other:?}"),
            }
        }
    }
    let source = HashMap::from([("print_flow_ratio".to_owned(), ConfigValue::Float(0.0))]);
    match resolve_source(&registry, source, &ResolutionTarget::default()) {
        Err(ResolutionError::Application(ConfigResolutionError::OutOfRange { key, .. })) => {
            assert_eq!(key, "print_flow_ratio")
        }
        other => panic!("expected OutOfRange for print_flow_ratio=0.0, got {other:?}"),
    }
}
