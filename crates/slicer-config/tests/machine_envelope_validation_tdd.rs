//! Packet 27 AC-N1: production config validation for the machine-envelope,
//! input-shaping, and power-loss-recovery keys.
//!
//! Every case enters through `assemble_registry` -> `ConfigIngestor` ->
//! `resolve_scope_stack`; bounds reject during resolution, and enum domains
//! reject through the validated `ResolvedConfig` accessors. Every rejection
//! names the offending key.

use std::collections::HashMap;

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigIngestor, ConfigSchemaRegistry, ExpansionContext,
    HostChannels, ResolutionError, ResolutionTarget,
};
use slicer_ir::resolved_config::PowerLossRecoveryMode;
use slicer_ir::{ConfigResolutionError, ConfigValue, ResolvedConfig};

fn live_registry() -> ConfigSchemaRegistry {
    assemble_registry(&[], &HostChannels::from_live())
        .expect("live host channels must assemble")
        .registry
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

fn resolve_input(
    registry: &ConfigSchemaRegistry,
    key: &str,
    value: ConfigValue,
) -> Result<ResolvedConfig, ResolutionError> {
    let mut ingestor = ConfigIngestor::new(registry);
    ingestor
        .ingest_flat(&HashMap::from([(key.to_owned(), value)]))
        .unwrap_or_else(|error| panic!("ingesting {key} failed unexpectedly: {error:?}"));
    let scoped = ingestor.finish().scoped;
    resolve_scope_stack(
        registry,
        &scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
}

#[test]
fn ac_n1_out_of_range_machine_and_shaping_keys_reject_in_resolution() {
    let registry = live_registry();
    for (key, value) in [
        ("machine_max_acceleration_x", -5.0),
        ("machine_max_junction_deviation", 0.35),
        ("input_shaping_freq_x", 1200.0),
        ("input_shaping_damp_y", 1.5),
    ] {
        let error = resolve_input(&registry, key, ConfigValue::Float(value))
            .expect_err("out-of-range value must reject during resolution");
        match error {
            ResolutionError::Application(ConfigResolutionError::OutOfRange {
                key: rejected_key,
                ..
            }) => assert_eq!(rejected_key, key, "out-of-range rejection must name {key}"),
            other => panic!("expected OutOfRange for {key}={value}, got {other:?}"),
        }
    }
}

#[test]
fn ac_n1_invalid_enum_domains_reject_through_resolved_accessors() {
    let registry = live_registry();

    let shaping = resolve_input(
        &registry,
        "input_shaping_type",
        ConfigValue::String("BOGUS".to_owned()),
    )
    .expect("string domain validation is owned by the ResolvedConfig accessor");
    let error = shaping
        .input_shaping_config()
        .expect_err("BOGUS input_shaping_type must reject");
    assert!(
        error.contains("input_shaping_type"),
        "error must name input_shaping_type: {error}"
    );

    let power_loss = resolve_input(
        &registry,
        "enable_power_loss_recovery",
        ConfigValue::String("bogus".to_owned()),
    )
    .expect("string domain validation is owned by the ResolvedConfig accessor");
    let error = power_loss
        .enable_power_loss_recovery()
        .expect_err("bogus enable_power_loss_recovery must reject");
    assert!(
        error.contains("enable_power_loss_recovery"),
        "error must name enable_power_loss_recovery: {error}"
    );
}

#[test]
fn ac_n1_legacy_power_loss_spellings_ingest_and_normalize() {
    let registry = live_registry();
    for (spelling, expected) in [
        ("1", PowerLossRecoveryMode::Enable),
        ("true", PowerLossRecoveryMode::Enable),
        ("0", PowerLossRecoveryMode::Disable),
        ("false", PowerLossRecoveryMode::Disable),
        (
            "printer_configuration",
            PowerLossRecoveryMode::PrinterConfiguration,
        ),
    ] {
        let resolved = resolve_input(
            &registry,
            "enable_power_loss_recovery",
            ConfigValue::String(spelling.to_owned()),
        )
        .unwrap_or_else(|error| panic!("legacy spelling {spelling:?} must resolve: {error:?}"));
        assert_eq!(
            resolved
                .enable_power_loss_recovery()
                .expect("legacy spelling must normalize"),
            expected,
            "legacy spelling {spelling:?}"
        );
    }
}

#[test]
fn packet27_defaulted_host_keys_seed_canonical_defaults_through_resolution() {
    let registry = live_registry();
    let mut ingestor = ConfigIngestor::new(&registry);
    ingestor
        .ingest_flat(&HashMap::new())
        .expect("empty input must ingest");
    let scoped = ingestor.finish().scoped;
    let resolved = resolve_scope_stack(
        &registry,
        &scoped,
        &ResolutionTarget::default(),
        &expansion(),
    )
    .expect("defaults must resolve");
    assert_eq!(
        resolved.extensions.get("emit_machine_limits_to_gcode"),
        Some(&ConfigValue::Bool(true))
    );
    assert_eq!(
        resolved.extensions.get("enable_power_loss_recovery"),
        Some(&ConfigValue::String("printer_configuration".to_owned()))
    );
    assert_eq!(
        resolved.extensions.get("input_shaping_emit"),
        Some(&ConfigValue::Bool(false))
    );
    assert_eq!(
        resolved.extensions.get("input_shaping_type"),
        Some(&ConfigValue::String("Default".to_owned()))
    );
    assert_eq!(
        resolved.extensions.get("input_shaping_freq_x"),
        Some(&ConfigValue::Float(0.0))
    );
    assert_eq!(
        resolved.extensions.get("input_shaping_damp_y"),
        Some(&ConfigValue::Float(0.1))
    );
    assert!(resolved.emit_machine_limits_to_gcode().unwrap());
    assert_eq!(
        resolved.enable_power_loss_recovery().unwrap(),
        PowerLossRecoveryMode::PrinterConfiguration
    );
    assert!(
        !resolved
            .extensions
            .contains_key("machine_max_acceleration_x"),
        "unseeded machine_max_* keys must remain absent so the envelope stays silent"
    );
}
